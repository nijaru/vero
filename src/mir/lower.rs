//! Type-parametric `CheckedBody -> MIR` builder (`Builder<E: MirTypeEnv>`).
//!
//! Lower each checked body independently. Specialization binds the symbolic
//! provider interface to the caller's activation using MIR alone.

mod cleanup;
mod comptime;
mod indexed;
mod ownership;

use super::{
    AccessPlan, AggregateKind, Block, BlockId, Body, BodyOwner, CallArg, CallPlan, CaptureOperand,
    ComptimeBranchPlan, ComptimeLoopPlan, DeviceInst, DispatchArm, DispatchPlan, Edge,
    EnvironmentPlan, ExitSite, Generic, GenericTypeEnv, Inst, InstKind, Local, LocalId, LocalKind,
    LoopBound, MirBuiltinOp, MirCallTarget, MirComptimeExpr, MirComptimePredicate, MirConstant,
    MirConstantValue, MirModule, MirTy, MirTypeEnv, Obligation, ObligationKind, ObligationOp,
    OpenPlan, OpenTarget, OriginId, PendingExitId, PendingExitSpec, PendingRoute, PendingRouteSpec,
    Phase, Place, PlaceId, PlaceProjection, Region, RepeatLen, ResumePlan, ResumeTarget, Scope,
    ScopeId, StableBodyKey, StorePlan, StoreTarget, Structure, StructuredBody, Terminator,
    TrapPlan, ValueDef, ValueId, ValueKind, ValueProjection,
};
use crate::checked::gpu::{GpuOp, GpuType};
use crate::checked::ownership::ClosureContext;
use crate::checked::{
    Acquisition, BinaryOp, BuiltinOp, CallTarget, CheckedArgument, CheckedBlock, CheckedCondition,
    CheckedExpr, CheckedExprKind as Expr, CheckedLocal, CheckedLoopHead, CheckedParam,
    CheckedPattern, CheckedPatternKind as Pattern, CheckedPlace, CheckedProgram, CheckedStmt,
    CheckedTest, ComptimePredicate, DeferId, Exit, ExprId, FnId, GenericParams,
    LocalId as CheckedLocalId, LoopId, ParamIntent, Projection, Type, UnaryOp, VariantId,
};
use crate::diag::Span;
use std::collections::{BTreeMap, BTreeSet};

/// Profile a closure before its environment parameters exist.
pub(crate) fn capture_body(
    program: &CheckedProgram,
    generics: &GenericParams,
    locals: &[CheckedLocal],
    block: &CheckedBlock,
) -> StructuredBody<Type, Generic> {
    let env = GenericTypeEnv::new(program);
    let owner = BodyOwner::Function {
        id: FnId(program.functions.len()),
        name: "closure".into(),
    };
    let mut builder = Builder::new(program, &env, owner, Type::Void, 0, block.span);
    builder.bind_function_locals(locals, &[], block.span);
    builder.locals = locals;
    builder.generics = generics.clone();
    builder.lower_root_block(block, block.span);
    builder.finish()
}

pub(crate) fn finish_module(program: &mut CheckedProgram) {
    program.mir.entry = program.entry;
    program
        .mir
        .device_functions
        .clone_from(&program.gpu.device_functions);
    for (idx, f) in program.functions.iter().enumerate() {
        if f.boundary == crate::checked::FunctionBoundary::CImport {
            continue;
        }
        let id = FnId(idx);
        if !program.mir.device_functions.contains(&id) {
            program.mir.host_functions.insert(id);
        }
        if let Some(body) = program.mir.functions.get(&id) {
            // A constant initializer can demand a function before module
            // identities are installed. Finalize its key without relowering.
            if !f.is_builtin && body.0.stable_key.module_path.is_empty() {
                let key = function_key(&GenericTypeEnv::new(program), id);
                program.mir.functions.get_mut(&id).unwrap().0.stable_key = key;
            }
        } else {
            // Intrinsics (including hand-constructed wrappers) and deferred declarations.
            debug_assert!(
                f.is_builtin || program.deferred_bodies.contains(&id),
                "missing checked body {}",
                f.name
            );
            let body = build_function(program, &GenericTypeEnv::new(program), id);
            program.mir.functions.insert(id, body);
        }
    }
}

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
        if func.boundary == crate::checked::FunctionBoundary::CImport {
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
    let f = &program.functions[fn_id.0];
    function_body(program, env, fn_id, &f.locals, &f.body)
}

pub(crate) fn function_body<E: MirTypeEnv, P: Phase>(
    program: &CheckedProgram,
    env: &E,
    fn_id: FnId,
    locals: &[CheckedLocal],
    block: &CheckedBlock,
) -> StructuredBody<E::Ty, P> {
    let func = &program.functions[fn_id.0];
    let ret_ty = env.resolve_type(&func.call_type());
    let key = function_key(env, fn_id);
    let owner = BodyOwner::Function {
        id: fn_id,
        name: key.owner_name.clone(),
    };
    let mut builder = Builder::new(program, env, owner, ret_ty, func.params.len(), func.span);
    builder.closure = func.closure.as_deref();
    builder.body.stable_key = key;
    builder.bind_function_locals(locals, &func.params, func.span);
    builder.locals = locals;
    if let Some(accessor) = &func.accessor {
        // The provider can distinguish a miss from a resumed caller, but the
        // caller alone determines the concrete routes, payloads and receipts.
        let spec = builder.body.semantics.pending_specs.push(PendingExitSpec {
            routes: [PendingRoute::Miss, PendingRoute::Normal]
                .map(|route| PendingRouteSpec {
                    route,
                    payload_ty: None,
                })
                .into(),
            allowed_gpu_slots: BTreeSet::new(),
        });
        builder.body.semantics.provider = Some(super::ProviderPlan {
            yielded_ty: env.resolve_type(&accessor.ty),
            pending_spec: spec,
        });
    }
    if !P::IS_SPECIALIZED
        && (func.is_builtin || program.deferred_bodies.contains(&fn_id))
        && block.statements.is_empty()
        && block.tail.is_none()
        && block.exit.is_none()
    {
        // Intrinsic and deferred library declarations have no executable body.
        // Preserve their identity without inventing a unit return.
        builder.terminate(Terminator::Unreachable);
    } else {
        if let Some(facts) = &mut builder.body.semantics.ownership {
            facts.writeback_outputs = func
                .params
                .iter()
                .filter(|p| {
                    p.writeback_sources().next().is_some()
                        || builder
                            .closure
                            .is_some_and(|c| c.is_visitor && p.intent.access() == ParamIntent::Mut)
                })
                .map(|p| builder.local_map[&p.local])
                .collect();
        }
        builder.enter_function(func);
        builder.lower_root_block(block, func.span);
    }
    builder.finish()
}

fn module_identity(program: &CheckedProgram, span: Span) -> String {
    let module = program
        .modules
        .iter()
        .find(|m| m.files.contains(&span.file));
    module.map(|m| m.stable_path.clone()).unwrap_or_default()
}

pub(crate) fn function_key<E: MirTypeEnv>(env: &E, id: FnId) -> StableBodyKey {
    let program = env.program();
    let func = &program.functions[id.0];
    use crate::checked::DefinitionOwner;
    let module_path = module_identity(program, func.span);
    let mut signature_hash = crate::cache::signature_key(program, id);
    let owner_name = if let Some(context) = &func.closure {
        let ordinal = program.functions[..id.0]
            .iter()
            .filter(|f| f.closure.as_ref().is_some_and(|c| c.owner == context.owner))
            .count();
        let owner = match context.owner {
            Some(DefinitionOwner::Function(parent)) => {
                signature_hash = crate::cache::digest(&(
                    crate::cache::function_owner_key(program, parent),
                    signature_hash,
                ));
                program.functions[parent.0].name.clone()
            }
            Some(DefinitionOwner::Test(index)) => format!("test:{}", program.tests[index].name),
            None => "initializer".into(),
        };
        format!("{owner}::closure@{ordinal}")
    } else {
        func.name.clone()
    };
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
    test_body(program, env, index, test, &test.locals, &test.body)
}

pub(crate) fn test_body<E: MirTypeEnv, P: Phase>(
    program: &CheckedProgram,
    env: &E,
    index: usize,
    test: &CheckedTest,
    locals: &[CheckedLocal],
    block: &CheckedBlock,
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
    builder.body.stable_key.module_path = module_identity(program, test.span);
    builder.body.stable_key.signature_hash = crate::cache::digest(&(
        "test",
        test.err_ty
            .as_ref()
            .map(|t| crate::cache::instance_type(program, t)),
    ));
    builder.bind_function_locals(locals, &[], test.span);
    builder.locals = locals;
    builder.lower_root_block(block, test.span);
    builder.finish()
}

/// Active loop targets inside the current lexical frame.
#[derive(Clone, Copy)]
struct LoopContext {
    cleanup_depth: usize,
    continuing: BlockId,
    merge: BlockId,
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
    Dead(LocalId),
    Step(ValueId, Span),
    Keep(ValueId),
    Release(ValueId),
    Backing(LocalId),
    Resume(CheckedLocalId),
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

type EarlyCleanupGroup = (Vec<CleanupAction>, Vec<(Exit, u32, BlockId)>);

/// Type-parametric `CheckedBody -> MIR` builder.
pub struct Builder<'p, 'e, E: MirTypeEnv, P: Phase> {
    program: &'p CheckedProgram,
    env: &'e E,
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
    gpu_scopes: Vec<LocalId>,
    reserved_gpu: BTreeMap<usize, LocalId>,
    locals: &'p [CheckedLocal],
    generics: GenericParams,
    closure: Option<&'p ClosureContext>,
    operands: BTreeMap<ExprId, ValueId>,
    cursor_indices: BTreeMap<ExprId, PlaceId>,
    temporaries: BTreeMap<ExprId, CleanupAction>,
    cleanup: Vec<CleanupAction>,
    caller_projections: Vec<CallerProjection>,
    /// Active pending exit flowing through a provider's resume path when an outer
    /// accessor resumes an inner accessor (`outer.nested()` resuming `self.slot.entry()`).
    active_resumed_pending: Option<(PendingExitId, ValueId)>,
    defer_pending: Option<ValueId>,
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
        if !P::IS_SPECIALIZED {
            body.semantics.ownership = Some(Box::default());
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
            locals: &[],
            generics: GenericParams::default(),
            closure: None,
            operands: BTreeMap::new(),
            cursor_indices: BTreeMap::new(),
            temporaries: BTreeMap::new(),
            cleanup: Vec::new(),
            caller_projections: Vec::new(),
            active_resumed_pending: None,
            defer_pending: None,
        }
    }

    fn resolve_ty(&self, ty: &Type) -> E::Ty {
        self.env.resolve_type(ty)
    }
    fn provider_spec(&self) -> Option<PendingExitId> {
        self.body
            .semantics
            .provider
            .as_ref()
            .map(|p| p.pending_spec)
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
        self.value_flow(val, &kind, span);
        self.body.blocks[self.current].instructions.push(Inst {
            id,
            result: Some(val),
            kind,
            origin,
        });
        val
    }

    fn emit_void(&mut self, kind: InstKind, span: Span) -> super::InstId {
        let origin = self.origin(span);
        let id = self.body.next_inst_id();
        if let InstKind::Effect(ObligationOp::DropLocal { local }) = kind
            && !P::IS_SPECIALIZED
        {
            self.drop_use(id, local, None);
        }
        self.body.blocks[self.current].instructions.push(Inst {
            id,
            result: None,
            kind,
            origin,
        });
        id
    }

    fn terminate(&mut self, term: Terminator) {
        if !self.terminated {
            let term = match (term, self.provider_spec()) {
                (Terminator::Return(result), Some(spec)) => {
                    let span = self
                        .body
                        .source
                        .span(self.body.scopes[self.current_scope].origin);
                    Terminator::Complete {
                        pending: self.provider_pending(spec, span),
                        result,
                    }
                }
                (term, _) => term,
            };
            self.refinements(&term);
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
        self.lower_block_in(block, None)
    }

    fn lower_block_in(
        &mut self,
        block: &CheckedBlock,
        entry: Option<CleanupAction>,
    ) -> Option<ValueId> {
        let depth = self.cleanup.len();
        let parent_scope = self.current_scope;
        let origin = self.origin(block.span);
        let scope = self.body.scopes.push(Scope {
            parent: Some(parent_scope),
            origin,
        });
        self.current_scope = scope;

        // The synthetic intrinsic declaration describes the operation but
        // never admits work itself. Its callers own the registrar.
        let gpu = gpu_registrar(block)
            .filter(|_| !self.is_intrinsic_body())
            .map(|id| {
                let slot = self
                    .reserved_gpu
                    .get(&id)
                    .copied()
                    .unwrap_or_else(|| self.alloc_gpu(id, block.span));
                self.body.obligations.push(Obligation {
                    scope,
                    kind: ObligationKind::GpuScope(slot),
                });
                self.emit_void(
                    InstKind::Effect(ObligationOp::InitGpuScope { slot }),
                    block.span,
                );
                self.gpu_scopes.push(slot);
                // Physical drains can precede destruction of a ticket. Only
                // the end of registrar storage is an escape boundary.
                if !P::IS_SPECIALIZED {
                    self.cleanup.push(CleanupAction::Dead(slot));
                }
                self.cleanup.push(CleanupAction::Gpu(slot));
                slot
            });
        self.cleanup.extend(entry);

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
            // Failed bindings enter the else block before acquiring locals.
            match stmt {
                CheckedStmt::Bind { pattern, .. } => self.register_pattern(pattern, gpu),
                CheckedStmt::Defer(id, _) => self.cleanup.push(CleanupAction::Defer(*id)),
                _ => {}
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
                            exit,
                            Some(val),
                            block.tail.as_deref().map(|t| &t.ty),
                            block.tail.as_deref().map_or(block.span, |t| t.span),
                        );
                        None
                    } else {
                        self.emit_normal_cleanup(depth, block.span);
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

        self.cleanup.truncate(depth);
        if gpu.is_some() {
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
                if op.is_none()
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
                    let inst = self.emit_void(
                        InstKind::StoreIndex {
                            base,
                            index,
                            value: item,
                            proven_in_bounds: true,
                        },
                        value.span,
                    );
                    self.assignment(inst, place, false, value, item, None);
                    return Some(());
                }
                if op.is_none()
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
                    self.protect_operand(value.id);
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
                    let inst = self.emit_void(
                        InstKind::StoreIndex {
                            base,
                            index,
                            value: rhs,
                            proven_in_bounds: self.program.proven_indexes.contains(&idx.id),
                        },
                        place.span,
                    );
                    self.assignment(inst, place, false, value, rhs, None);
                    return Some(());
                }
                let (target, rhs) = if op.is_some() {
                    let p = self.lower_place(place)?;
                    let addr = self.emit_val(
                        InstKind::AddressOf(p),
                        MirTy::PlaceRef(self.body.places[p].ty.clone()),
                        place.span,
                    );
                    if !P::IS_SPECIALIZED {
                        let pin = self.pin(place, value.id, None);
                        self.body
                            .semantics
                            .ownership
                            .as_mut()
                            .unwrap()
                            .accesses
                            .insert(addr, pin);
                    }
                    let rhs = self.lower_expr(value)?;
                    if !P::IS_SPECIALIZED {
                        self.emit_void(
                            InstKind::Effect(ObligationOp::LiveUses(Box::new([addr]))),
                            place.span,
                        );
                    }
                    (StoreTarget::Address(addr), rhs)
                } else {
                    let rhs = self.lower_expr(value)?;
                    self.protect_operand(value.id);
                    (StoreTarget::Place(self.lower_place(place)?), rhs)
                };
                let store_id = self.body.semantics.stores.push(StorePlan {
                    target,
                    value: rhs,
                    op: *op,
                    partial_init: false,
                });
                self.body
                    .semantics
                    .provenance
                    .assignments
                    .insert(store_id, place.span);
                let inst = self.emit_void(InstKind::Store(store_id), value.span);
                self.assignment(inst, place, op.is_some(), value, rhs, None);
                Some(())
            }
            CheckedStmt::Defer(id, expr) => {
                self.body.semantics.provenance.defers.push(expr.span);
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
                self.access(
                    expr,
                    addr,
                    expr.acquisition.unwrap_or(Acquisition::Read),
                    &[],
                    false,
                    expr.acquisition == Some(Acquisition::MatchRead),
                );
                self.emit_provider_yield(addr, expr.span);
                Some(())
            }
            CheckedStmt::YieldIfPresent(expr) => {
                let addr = self.lower_expr(expr)?;
                let BodyOwner::Function { id, .. } = self.body.owner else {
                    unreachable!()
                };
                let func = &self.program.functions[id.0];
                let failure = func.result_header_err.clone();
                if func.guaranteed_yield() {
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
        let ty = self
            .body
            .semantics
            .provider
            .as_ref()
            .unwrap()
            .yielded_ty
            .clone();
        let addr = self.emit_val(
            InstKind::PresentAddress {
                address,
                activation: None,
            },
            MirTy::PlaceRef(ty),
            span,
        );
        self.emit_provider_yield(addr, span);
    }

    fn emit_provider_yield(&mut self, address: ValueId, span: Span) {
        let spec = self.provider_spec().expect("yield outside accessor");
        let resume = self.new_block();
        self.terminate(Terminator::Yield {
            address,
            resume: Edge::goto(resume),
        });
        let pending = self.add_block_param(resume, MirTy::PendingExit(spec), span);
        self.active_resumed_pending = Some((spec, pending));
        self.switch_to(resume);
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
        let projections = self.lower_projections(place)?;
        let ty = self.resolve_ty(&place.ty);
        Some(self.body.places.push(Place {
            root,
            projections,
            ty,
        }))
    }

    fn lower_projections(&mut self, place: &CheckedPlace) -> Option<Box<[PlaceProjection<E::Ty>]>> {
        let mut projections = Vec::with_capacity(place.projections.len());
        for proj in &place.projections {
            let start = (
                self.current,
                self.body.blocks[self.current].instructions.len(),
            );
            if let Projection::Index(expr) = proj
                && let Some(slot) = self.cursor_indices.remove(&expr.id)
            {
                projections.push(PlaceProjection::Index {
                    index: self.copy_place(slot, expr.span),
                    proven_in_bounds: self.program.proven_indexes.contains(&expr.id),
                });
                continue;
            }
            let lowered = self.lower_projection(proj)?;
            if let Projection::Index(expr) = proj
                && !P::IS_SPECIALIZED
                && self.needs_pin(place, projections.len())
                && let PlaceProjection::Index { index, .. } = lowered
            {
                let pin = self.pin(place, expr.id, Some(projections.len()));
                self.body
                    .semantics
                    .ownership
                    .as_mut()
                    .unwrap()
                    .index_pins
                    .entry(start)
                    .or_default()
                    .push((pin, index));
            }
            projections.push(lowered);
        }
        Some(projections.into_boxed_slice())
    }

    fn full_expression<T>(
        &mut self,
        span: Span,
        lower: impl FnOnce(&mut Self) -> Option<T>,
    ) -> Option<T> {
        let depth = self.cleanup.len();
        let result = lower(self);
        while self.cleanup.len() > depth {
            if let CleanupAction::Backing(local) = self.cleanup.pop().unwrap()
                && result.is_some()
                && !self.terminated
            {
                self.emit_void(InstKind::Effect(ObligationOp::DropLocal { local }), span);
            }
        }
        result
    }

    fn release_temp(&mut self, id: ExprId, span: Span) {
        let op = match self.temporaries.get(&id) {
            Some(&CleanupAction::Release(value)) => ObligationOp::DropValue { value },
            Some(&CleanupAction::Backing(local)) => ObligationOp::DropLocal { local },
            _ => return,
        };
        self.emit_void(InstKind::Effect(op), span);
    }

    fn lower_expr(&mut self, expr: &CheckedExpr) -> Option<ValueId> {
        self.lower_expr_in(expr, expr.acquisition, false)
    }

    // A call owns the acquisition of its callee and arguments. In particular,
    // invoking an `own once` place moves it even without an explicit `take`.
    fn lower_expr_in(
        &mut self,
        expr: &CheckedExpr,
        mode: Option<Acquisition>,
        task: bool,
    ) -> Option<ValueId> {
        let depth = self.cleanup.len();
        if self.program.unsafe_blocks.contains(&expr.id) {
            self.body.semantics.provenance.unsafe_sites.push(expr.span);
        }
        if matches!(expr.kind, Expr::Scope { .. }) {
            self.body.semantics.provenance.scopes.push(expr.span);
        }
        if matches!(expr.kind, Expr::Match(..))
            || matches!(&expr.kind, Expr::If(c,..) if matches!(**c,CheckedCondition::Let(..)))
        {
            self.body
                .semantics
                .provenance
                .pattern_branches
                .push(expr.span);
        }
        self.inspect(expr, mode);
        let acquisition = crate::checked::ownership::Contracts::acquisition(
            expr,
            mode.unwrap_or(Acquisition::Read),
        )
        .0;
        let result = self.lower_expr_inner(expr, acquisition, task);
        // Completed operands have transferred to the result. Only borrowed
        // backing survives until the surrounding full expression ends.
        self.cleanup
            .extract_if(depth.., |a| !matches!(a, CleanupAction::Backing(_)))
            .for_each(drop);
        let v = result?;
        if let Some(facts) = &mut self.body.semantics.ownership {
            self.operands.insert(expr.id, v);
            facts.expressions.entry(v).or_insert(expr.id);
            self.expression_flow(expr, v);
            self.access(
                expr,
                v,
                mode.unwrap_or(Acquisition::Read),
                &[],
                false,
                acquisition == Acquisition::MatchRead,
            );
        }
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
                || acquisition == Acquisition::Move)
        {
            self.temporaries.insert(expr.id, CleanupAction::Release(v));
        }
        Some(v)
    }

    fn lower_expr_inner(
        &mut self,
        expr: &CheckedExpr,
        acquisition: Acquisition,
        task: bool,
    ) -> Option<ValueId> {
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
                Self::const_operand(Type::Param(*i), self.env.checked_type(&ty)),
                ty,
                expr.span,
            )),
            Expr::ConstValue(e) => {
                Some(self.emit_const(MirConstantValue::ConstExpr(e.clone()), ty, expr.span))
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
                let access_id = self.body.semantics.accesses.push(AccessPlan {
                    place: mir_place,
                    acquisition,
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
                let entry = if let Some(checked_reg) = registrar {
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
                    Some(CleanupAction::Drain(reg_local))
                } else if let Some(dl) = deadline_val {
                    let slot = self.alloc_temp_local(
                        &format!("__cancel_{}", expr.id.0),
                        self.env.ptr_ty(),
                        LocalKind::CancelContext { expr_id: expr.id },
                        expr.span,
                    );
                    self.body.obligations.push(Obligation {
                        scope: self.current_scope,
                        kind: ObligationKind::CancelContext(slot),
                    });
                    self.emit_void(
                        InstKind::Effect(ObligationOp::EnterCancelContext { slot, deadline: dl }),
                        expr.span,
                    );
                    Some(CleanupAction::End(slot))
                } else {
                    None
                };
                self.lower_block_in(body, entry)
            }
            Expr::Spawn {
                registrar,
                task,
                direct,
            } => {
                let reg_val = self.lower_expr(registrar)?;
                self.access(registrar, reg_val, Acquisition::Read, &[], false, true);
                let env_val = self.lower_expr_in(task, task.acquisition, true)?;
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
                if elems.is_empty()
                    && let Some((exit, owner)) = self
                        .closure
                        .and_then(|c| c.exit_moves.get(&expr.id))
                        .cloned()
                {
                    let place = self.lower_place(&owner)?;
                    let origin = self.origin(owner.span);
                    let site = self
                        .body
                        .semantics
                        .exit_sites
                        .push(ExitSite { exit, origin });
                    self.emit_void(
                        InstKind::Effect(ObligationOp::ProtectPlace { place, site }),
                        owner.span,
                    );
                }
                let mut vals = Vec::with_capacity(elems.len());
                for e in elems {
                    vals.push(self.lower_expr(e)?);
                    self.protect_operand(e.id);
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
                    self.protect_operand(e.id);
                }
                Some(self.emit_val(
                    InstKind::Aggregate(AggregateKind::Array, vals.into_boxed_slice()),
                    MirTy::Value(ty),
                    expr.span,
                ))
            }
            Expr::Repeat(item, len_ty) => {
                let val = self.lower_expr(item)?;
                let len = len_ty.as_ref().clone();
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
                    self.protect_operand(field_expr.id);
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
                    self.protect_operand(field_expr.id);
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
                    if !P::IS_SPECIALIZED && base.projects_through_pool_view() {
                        self.access(base, base_val, Acquisition::Read, &[], false, true);
                    }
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
                    if !P::IS_SPECIALIZED
                        && matches!(base.kind, Expr::Place(_))
                        && base.acquisition != Some(Acquisition::Move)
                    {
                        self.snapshot(parent, base, base.acquisition.unwrap_or(Acquisition::Read));
                    }
                    let mut place = self.body.places[parent].clone();
                    let mut path = place.projections.into_vec();
                    path.push(self.lower_projection(proj)?);
                    place.projections = path.into_boxed_slice();
                    place.ty = ty.clone();
                    let place = self.body.places.push(place);
                    let access = self
                        .body
                        .semantics
                        .accesses
                        .push(AccessPlan { place, acquisition });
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
                    self.access(
                        &cap.value,
                        val,
                        cap.formation,
                        &cap.accesses,
                        false,
                        matches!(cap.formation, Acquisition::Read | Acquisition::Mut),
                    );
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
                if !P::IS_SPECIALIZED {
                    let op = self.environment(captures);
                    let dependent = task
                        || matches!(&expr.ty, Type::Closure(shape) if shape.named_captures && !shape.signature.owned);
                    let facts = self.body.semantics.ownership.as_mut().unwrap();
                    facts.environments.insert(
                        env_id,
                        super::semantics::Environment {
                            dependent,
                            captures: op,
                        },
                    );
                }
                Some(self.emit_val(
                    InstKind::MakeEnvironment(env_id),
                    MirTy::Value(ty),
                    expr.span,
                ))
            }
            Expr::FunctionAddress(fn_id, args) => Some(self.emit_const(
                MirConstantValue::FunctionAddress {
                    id: *fn_id,
                    type_args: args.clone().into(),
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
            Expr::Call(target, args) => self.lower_call(expr.id, target, args, &expr.ty, expr.span),
            Expr::Propagate { value, failure } => {
                let scrutinee = self.lower_expr(value)?;
                let (ok_var, err_var, err_ty) = match &value.ty {
                    Type::Result { err, .. } => (VariantId::Ok, VariantId::Err, Some(err.as_ref())),
                    Type::Option(_) => (VariantId::Some, VariantId::None, None),
                    _ => unreachable!("checked propagate on non-Result/Option"),
                };
                // A proven never error has no failure edge or continuation route.
                if let Some(exit) = failure {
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
                    self.lower_exit_transfer(*exit, err_payload, err_ty, expr.span);
                    self.switch_to(ok_bb);
                }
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
                let pre_pending = self.active_resumed_pending;
                let merged = self.provider_merge(
                    merge_bb,
                    self.provider_spec().is_some() && count_yields_in_expr(&arm.body) > 0,
                    expr.span,
                );
                self.goto_merge(merge_bb, ok_val, merged, expr.span);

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
                let depth = self.cleanup.len();
                self.register_pattern(&arm.pattern, None);
                if let Some(arm_val) =
                    self.full_expression(arm.body.span, |this| this.lower_expr(&arm.body))
                    && !self.terminated
                {
                    self.emit_normal_cleanup(depth, arm.body.span);
                    if !self.terminated {
                        self.goto_merge(merge_bb, result_param.map(|_| arm_val), merged, expr.span);
                    }
                }
                self.cleanup.truncate(depth);
                self.switch_to(merge_bb);
                self.active_resumed_pending = merged.or(pre_pending);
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
                let pre_pending = self.active_resumed_pending;
                let merged = self.provider_merge(
                    merge_bb,
                    self.provider_spec().is_some() && count_yields_in_expr(fallback_expr) > 0,
                    expr.span,
                );
                self.goto_merge(merge_bb, result_param.map(|_| some_val), merged, expr.span);

                self.switch_to(none_bb);
                if let Some(fb) = self.lower_expr(fallback_expr)
                    && !self.terminated
                {
                    self.goto_merge(merge_bb, result_param.map(|_| fb), merged, expr.span);
                }
                self.switch_to(merge_bb);
                self.active_resumed_pending = merged.or(pre_pending);
                Some(result_param.unwrap_or_else(|| self.emit_unit(expr.span)))
            }
            Expr::If(cond, then_block, else_expr) => {
                let then_bb = self.new_block();
                let else_bb = self.new_block();
                let merge_bb = self.new_block();
                let result_param = (!self.env.is_void(&ty))
                    .then(|| self.add_block_param(merge_bb, MirTy::Value(ty.clone()), expr.span));

                self.lower_condition(cond, then_bb, else_bb, expr.span, merge_bb)?;
                let pre_pending = self.active_resumed_pending;
                let branch_yields = self.provider_spec().is_some()
                    && (count_yields_in_block(then_block) > 0
                        || else_expr
                            .as_deref()
                            .is_some_and(|e| count_yields_in_expr(e) > 0));
                let merged = self.provider_merge(merge_bb, branch_yields, expr.span);

                let mut any_merge = false;
                self.switch_to(then_bb);
                self.active_resumed_pending = pre_pending;
                let depth = self.cleanup.len();
                let saved_generics = match cond.as_ref() {
                    CheckedCondition::Let(pattern, _) => {
                        self.register_pattern(pattern, None);
                        None
                    }
                    CheckedCondition::Comptime(ComptimePredicate::Capability(ty, witness)) => {
                        let saved = self.generics.clone();
                        self.generics.assume_trait(ty, witness);
                        Some(saved)
                    }
                    _ => None,
                };
                if let Some(tv) = self.lower_block(then_block)
                    && !self.terminated
                {
                    self.emit_normal_cleanup(depth, then_block.span);
                    if !self.terminated {
                        self.goto_merge(merge_bb, result_param.map(|_| tv), merged, expr.span);
                        any_merge = true;
                    }
                }

                self.cleanup.truncate(depth);
                if let Some(saved) = saved_generics {
                    self.generics = saved;
                }
                self.switch_to(else_bb);
                self.active_resumed_pending = pre_pending;
                match else_expr {
                    Some(e) => {
                        if let Some(ev) = self.lower_expr(e)
                            && !self.terminated
                        {
                            self.goto_merge(merge_bb, result_param.map(|_| ev), merged, expr.span);
                            any_merge = true;
                        }
                    }
                    None => {
                        self.goto_merge(merge_bb, None, merged, expr.span);
                        any_merge = true;
                    }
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
            Expr::Match(scrutinee_expr, arms) => {
                let scrutinee = self.scrutinee(
                    scrutinee_expr,
                    arms.iter().any(|a| self.borrows(&a.pattern)),
                )?;
                if arms.iter().any(|arm| arm.guard.is_some())
                    && let Some(facts) = &mut self.body.semantics.ownership
                {
                    // A rejected guard can rebind the source of the frozen value.
                    facts.guarded.insert(scrutinee.0);
                }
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
                    self.provider_spec().is_some()
                        && arms.iter().any(|a| count_yields_in_expr(&a.body) > 0),
                    expr.span,
                );
                let mut any_merge = false;
                for arm in arms {
                    self.active_resumed_pending = pre_pending;
                    let matched_bb = self.new_block();
                    let next_bb = self.new_block();
                    let mut stores = Vec::new();
                    self.test_pattern(&arm.pattern, scrutinee, matched_bb, next_bb, &mut stores);
                    self.switch_to(matched_bb);
                    let depth = self.cleanup.len();
                    if let Some(guard) = &arm.guard {
                        self.preview_pattern(&mut stores, guard.span);
                        let Some(gval) = self.full_expression(guard.span, |this| {
                            this.protect_operand(scrutinee_expr.id);
                            this.lower_expr(guard)
                        }) else {
                            self.cleanup.truncate(depth);
                            self.switch_to(next_bb);
                            continue;
                        };
                        let body_bb = self.new_block();
                        let rejected = self.new_block();
                        self.mark_selection(next_bb);
                        self.terminate(Terminator::Branch {
                            condition: gval,
                            yes: Edge::goto(body_bb),
                            no: Edge::goto(rejected),
                        });
                        self.switch_to(rejected);
                        self.emit_normal_cleanup(depth, guard.span);
                        self.cleanup.truncate(depth);
                        self.terminate(Terminator::Goto(Edge::goto(next_bb)));
                        self.switch_to(body_bb);
                    }
                    for store in stores {
                        self.emit_void(store, arm.body.span);
                    }
                    self.register_pattern(&arm.pattern, None);
                    self.commit_pattern(&arm.pattern, scrutinee, scrutinee_expr.id);
                    if let Some(val) =
                        self.full_expression(arm.body.span, |this| this.lower_expr(&arm.body))
                        && !self.terminated
                    {
                        self.emit_normal_cleanup(depth, arm.body.span);
                        if !self.terminated {
                            self.goto_merge(merge_bb, result_param.map(|_| val), merged, expr.span);
                            any_merge = true;
                        }
                    }
                    self.cleanup.truncate(depth);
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
            Expr::Loop(loop_id, head, body) => {
                self.lower_loop(*loop_id, head, body, &ty, expr.span)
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
            Expr::Transfer { exit, value } => {
                // `return f()?` forwards both variants unchanged when their
                // cleanup paths agree. Keep the full result as the outgoing
                // value so recursive tail calls don't unpack and rebuild it.
                if *exit == Exit::ReturnOk
                    && self.provider_spec().is_none()
                    && self.caller_projections.is_empty()
                    && let Some(v) = value
                    && let Expr::Propagate {
                        value: inner,
                        failure: None | Some(Exit::Fail),
                    } = &v.kind
                    // Drops and ownership-only storage ends are independent
                    // of the exit kind (unlike GPU receipts).
                    && self.cleanup.iter().all(|step| matches!(step, CleanupAction::Drop(_) | CleanupAction::Dead(_)))
                    && matches!(inner.ty, Type::Result { .. })
                    && self.resolve_ty(&inner.ty) == self.body.return_ty
                {
                    self.inspect(v, v.acquisition);
                    let result = self.lower_expr(inner)?;
                    if let Some(facts) = &mut self.body.semantics.ownership {
                        facts.inspected_success.insert(result, v.id);
                    }
                    self.lower_exit_transfer(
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
                self.body
                    .semantics
                    .provenance
                    .transfers
                    .insert(self.current, (*exit, expr.span));
                self.lower_exit_transfer(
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
            self.lower_expr_in(&arg.value, Some(arg.acquisition), false)
        }
    }

    fn is_intrinsic_body(&self) -> bool {
        self.env.is_generic()
            && self.provider_spec().is_none()
            && matches!(self.body.owner, BodyOwner::Function {id, ..} if self.program.functions.get(id.0).is_some_and(|f|f.is_builtin))
    }

    fn lower_call(
        &mut self,
        expr_id: ExprId,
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
            // A receiver can itself be a call with lane effects.
            let receiver = self.lower_expr(&args[0].value)?;
            let id = self.emit_void(
                InstKind::Device(DeviceInst::Barrier { workgroup: true }),
                span,
            );
            self.body
                .semantics
                .provenance
                .barrier_receivers
                .insert(id, receiver);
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
            CallTarget::Callable {
                callee,
                direct,
                acquisition,
                ..
            } => {
                let cv = self.lower_expr_in(callee, Some(*acquisition), false)?;
                self.access(
                    callee,
                    cv,
                    *acquisition,
                    &[],
                    false,
                    matches!(acquisition, Acquisition::Read | Acquisition::Mut),
                );
                if callee
                    .ty
                    .boxed_callable()
                    .is_some_and(|sig| sig.mode != crate::checked::CallableMode::Once)
                    && !matches!(callee.kind, Expr::Place(_))
                    && self.temporaries.contains_key(&callee.id)
                {
                    self.spill_backing(callee, cv);
                }
                self.protect_operand(callee.id);
                MirCallTarget::Callable {
                    callee: cv,
                    direct: *direct,
                }
            }
            // The intrinsic declaration has no lexical registrar. Actual calls
            // carry the caller's checked drain obligation.
            CallTarget::Builtin(op @ BuiltinOp::Gpu(GpuOp::Download))
                if self.is_intrinsic_body() =>
            {
                MirCallTarget::Builtin(MirBuiltinOp::Checked(op.clone()))
            }
            CallTarget::Builtin(BuiltinOp::Gpu(GpuOp::Download)) => {
                let &registrar = self.gpu_scopes.last().expect("checked readback scope");
                MirCallTarget::Builtin(MirBuiltinOp::GpuDownload { registrar })
            }
            CallTarget::Builtin(BuiltinOp::GpuSubmit(kernel, _))
            | CallTarget::Builtin(BuiltinOp::Gpu(crate::checked::gpu::GpuOp::Submit(kernel))) => {
                let &registrar = self.gpu_scopes.last().expect("checked submission scope");
                MirCallTarget::Builtin(MirBuiltinOp::GpuSubmit {
                    registrar,
                    kernel: *kernel,
                    types: match target {
                        CallTarget::Builtin(BuiltinOp::GpuSubmit(_, types)) => types.clone(),
                        _ => Vec::new(), // Specialized kernel already carries its arguments.
                    },
                })
            }
            CallTarget::Builtin(op) => MirCallTarget::Builtin(MirBuiltinOp::Checked(op.clone())),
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
                        super::ErasureKind::Concrete(Box::new(dt.map_types(Clone::clone)))
                    }
                    Erasure::Callable(sig) => {
                        super::ErasureKind::Callable(Box::new(sig.map_types(Clone::clone)))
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
            let arg_ty = &arg.value.ty;
            let val = match (arg_ty, arg.acquisition) {
                _ if is_pack_spread => {
                    self.lower_expr_in(&arg.value, Some(arg.acquisition), false)?
                }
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
                    let Expr::Call(
                        CallTarget::Callable {
                            callee,
                            direct,
                            acquisition,
                            ..
                        },
                        params,
                    ) = &arg.value.kind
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
                    self.lower_expr_in(callee, Some(*acquisition), false)?
                }
                (ty, acquisition) => {
                    let indirect = acquisition == Acquisition::Mut
                        || (borrow_inputs
                            && matches!(acquisition, Acquisition::Read | Acquisition::MatchRead)
                            && self.indirect(ParamIntent::Read, ty));
                    self.prepare_argument(arg, ty, indirect)?
                }
            };
            self.argument_access(arg, target, args, result_ty, val);
            self.retain_read_argument(arg);
            self.protect_operand(arg.value.id);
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
        if !P::IS_SPECIALIZED {
            let op = self.operation(target, args, result_ty, None);
            self.body
                .semantics
                .ownership
                .as_mut()
                .unwrap()
                .calls
                .insert(call_id, op);
        }
        if matches!(self.env.checked_type(&mir_ret), Type::Never) {
            let inst = self.emit_void(InstKind::Call(call_id), span);
            if let Some(facts) = &mut self.body.semantics.ownership {
                facts.inspected_instructions.insert(inst, expr_id);
            }
            self.terminate(Terminator::Unreachable);
            return None;
        }
        let result = if self.env.is_void(&mir_ret) {
            self.emit_void(InstKind::Call(call_id), span);
            self.emit_unit(span)
        } else {
            self.emit_val(InstKind::Call(call_id), MirTy::Value(mir_ret), span)
        };
        if !P::IS_SPECIALIZED
            && matches!(target,CallTarget::Function(f,_) if *f==self.program.builtins.replace)
            && result_ty.may_carry_view(self.program, &self.generics)
            && let Some(dst) = args.iter().find(|a| a.parameter == 0)
            && let Expr::Place(p) = &dst.value.kind
            && let Some(src) = args.iter().find(|a| a.parameter == 1)
            && let ValueKind::Inst { inst, .. } = self.body.values[result].kind
        {
            self.assignment(
                inst,
                p,
                false,
                &src.value,
                self.operands[&src.value.id],
                Some(result),
            );
        }
        Some(result)
    }

    fn provider_merge(
        &mut self,
        bb: BlockId,
        yields: bool,
        span: Span,
    ) -> Option<(PendingExitId, ValueId)> {
        let spec = self.provider_spec()?;
        (yields && self.body.semantics.pending_specs[spec].has_representation()).then(|| {
            (
                spec,
                self.add_block_param(bb, MirTy::PendingExit(spec), span),
            )
        })
    }
    fn goto_merge(
        &mut self,
        bb: BlockId,
        result: Option<ValueId>,
        merged: Option<(PendingExitId, ValueId)>,
        span: Span,
    ) {
        let pending = merged.map(|(spec, _)| self.provider_pending(spec, span));
        let args: Vec<_> = result.into_iter().chain(pending).collect();
        self.terminate(Terminator::Goto(Edge::with_args(bb, args)));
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
                self.body
                    .semantics
                    .provenance
                    .branches
                    .insert(self.current, span);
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
                    ComptimePredicate::Capability(t, w) => {
                        MirComptimePredicate::Capability(t.clone(), w.clone())
                    }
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
            && let Some(&CleanupAction::Release(value)) = self.temporaries.get(&arg.value.id)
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
            self.inspect(e, e.acquisition);
            let base = self.materialize(parent)?;
            if !P::IS_SPECIALIZED
                && matches!(parent.kind, Expr::Place(_))
                && parent.acquisition != Some(Acquisition::Move)
            {
                self.snapshot(
                    base,
                    parent,
                    parent.acquisition.unwrap_or(Acquisition::Read),
                );
            }
            let mut place = self.body.places[base].clone();
            let mut path = place.projections.into_vec();
            path.push(self.lower_projection(projection)?);
            place.projections = path.into_boxed_slice();
            place.ty = self.resolve_ty(&e.ty);
            let projected = self.body.places.push(place);
            if !P::IS_SPECIALIZED {
                self.projected_snapshot(projected, base, e, parent, projection);
            }
            return Some(projected);
        }
        let value = self.lower_expr(e)?;
        Some(self.spill_backing(e, value))
    }

    fn spill_backing(&mut self, e: &CheckedExpr, value: ValueId) -> PlaceId {
        let place = self.spill_temp(value, e.span);
        let root = self.body.places[place].root;
        if let Some(facts) = &mut self.body.semantics.ownership {
            facts.temp_backing_values.insert(root, value);
        }
        if let Some(action) = self.temporaries.get_mut(&e.id) {
            *action = CleanupAction::Backing(root);
            self.cleanup.push(*action);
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
        self.access(e, v, Acquisition::MatchRead, &[], false, true);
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

    // End tentative storage on rejection or early exit, but keep the whole
    // input as the only owner. Only owning stores need replay on acceptance.
    fn preview_pattern(&mut self, stores: &mut Vec<InstKind>, span: Span) {
        stores.retain(|store| {
            if let InstKind::Store(id) = store {
                let plan = &self.body.semantics.stores[*id];
                let StoreTarget::Place(place) = plan.target else {
                    unreachable!()
                };
                let root = self.body.places[place].root;
                if !P::IS_SPECIALIZED {
                    self.cleanup.push(CleanupAction::Dead(root));
                }
                let local = &self.body.locals[root];
                if !local.borrowed
                    && !self
                        .env
                        .checked_type(&local.ty)
                        .is_copy_in(self.program, &self.generics)
                {
                    let preview = self.body.semantics.stores.push(plan.clone());
                    self.body.semantics.tentative_stores.insert(preview);
                    self.emit_void(InstKind::Store(preview), span);
                    return true;
                }
            }
            self.emit_void(store.clone(), span);
            false
        });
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
                    if !P::IS_SPECIALIZED {
                        let (source, from) = self.alias_source(value);
                        stores.push(InstKind::Effect(ObligationOp::BindAlias {
                            local: mir_local,
                            source,
                            from,
                        }));
                    }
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
                        cleanup_depth: self.cleanup.len(),
                    },
                );
                if self.lower_block(iter_block).is_some() && !self.terminated {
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
                let ty = src.ty.clone();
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

        // Evaluate cursor indices under the usual projection pins. Keep the checked
        // place intact for constant-index disjointness and reborrow on each step.
        // A resumed accessor may enter the loop without SSA preheader dominance.
        if let CheckedLoopHead::Cursor(CheckedCondition::Let(_, step)) = head
            && let Expr::Call(_, args) = &step.kind
            && let Some(place) = args[0].value.place()
            && place
                .projections
                .iter()
                .any(|p| matches!(p, Projection::Index(_)))
        {
            let projections = self.lower_projections(place)?;
            for (proj, lowered) in place.projections.iter().zip(&projections) {
                if let (Projection::Index(expr), PlaceProjection::Index { index, .. }) =
                    (proj, lowered)
                {
                    let slot = self.spill_temp(*index, expr.span);
                    self.cursor_indices.insert(expr.id, slot);
                }
            }
        }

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

        let binding = match head {
            CheckedLoopHead::For(p, _) | CheckedLoopHead::ComptimeFor(p, _) => match p.kind {
                Pattern::Bind(id) => Some(self.local_map[&id]),
                _ => None,
            },
            _ => None,
        };
        self.body.semantics.provenance.loops.insert(header, super::LoopOrigin {
            span, body_span: body.span, entry: body_bb, binding,
            source_span: match head {
                CheckedLoopHead::For(_, e) | CheckedLoopHead::ComptimeFor(_, e) => match &e.kind {
                    Expr::Range {start:Some(start),..}=>start.span,
                    _=>e.span,
                },
                _=>span,
            },
            source: range_state.as_ref().map(|r| r.0).or_else(|| indexed.as_ref().map(|i| i.view)),
            bounded_range: matches!(head, CheckedLoopHead::For(_, e) if matches!(e.kind, Expr::Range { end: Some(_), .. })),
        });
        let preheader = self.current;
        self.terminate(Terminator::Goto(Edge::goto(header)));
        self.loops.insert(
            loop_id,
            LoopContext {
                continuing,
                merge,
                cleanup_depth: self.cleanup.len(),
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

        let depth = self.cleanup.len();
        if !P::IS_SPECIALIZED
            && let CheckedLoopHead::Cursor(CheckedCondition::Let(_, step)) = head
            && let Expr::Call(_, args) = &step.kind
            && let Some(&receiver) = self.operands.get(&args[0].value.id)
        {
            self.cleanup.push(CleanupAction::Step(receiver, step.span));
        }
        match head {
            CheckedLoopHead::For(pattern, _)
            | CheckedLoopHead::ComptimeFor(pattern, _)
            | CheckedLoopHead::While(CheckedCondition::Let(pattern, _))
            | CheckedLoopHead::Cursor(CheckedCondition::Let(pattern, _)) => {
                self.register_pattern(pattern, None)
            }
            _ => {}
        }
        let first_inner = self.body.blocks.len();
        self.switch_to(body_bb);
        if !P::IS_SPECIALIZED
            && let CheckedLoopHead::ComptimeFor(pattern, range) = head
            && self.program.pack_uses.contains(&range.id)
            && let Expr::Place(place) = &range.kind
        {
            let place = self.lower_place(place)?;
            let source = self.snapshot(place, range, Acquisition::MatchRead);
            if let Pattern::Bind(binding) = pattern.kind {
                self.emit_void(
                    InstKind::Effect(ObligationOp::BindAlias {
                        local: self.local_map[&binding],
                        source,
                        from: Box::new([]),
                    }),
                    pattern.span,
                );
            }
        }
        if self.lower_block(body).is_some() && !self.terminated {
            // A partition still needs the current binding for its final store.
            if bound != LoopBound::Partition {
                self.emit_normal_cleanup(depth, span);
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
        if !P::IS_SPECIALIZED && matches!(bound, LoopBound::Comptime(_)) {
            self.emit_void(
                InstKind::Effect(ObligationOp::IterationInvariant { entry: preheader }),
                span,
            );
        }
        if let Some(indexed) = indexed {
            self.advance_indexed(indexed, span);
            if bound == LoopBound::Partition {
                self.emit_normal_cleanup(depth, span);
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
            self.body.semantics.provenance.range_steps.insert(next_idx);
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

        self.cleanup.truncate(depth);
        self.loops.remove(&loop_id);
        self.active_resumed_pending = before_loop;
        self.switch_to(merge);
        Some(merge_param.unwrap_or_else(|| self.emit_unit(span)))
    }

    /// Lower only the caller's path through an accessor. Every yield reaches
    /// the same binding, and every completion rejoins at the pending dispatch.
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

        // Evaluate the receiver and extra arguments in source order.
        let arg_depth = self.cleanup.len();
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
        let target = CallTarget::Function(accessor, type_args.to_vec());
        self.argument_access(&args[0], &target, args, expr_ty, recv_addr);
        self.protect_operand(args[0].value.id);
        let mut extra_arg_vals = Vec::with_capacity(args.len().saturating_sub(1));
        for arg in &args[1..] {
            let p = &func.params[arg.parameter];
            let indirect = self.indirect(p.intent, &p.ty.substitute(type_args));
            let v = self.prepare_argument(arg, &arg.value.ty, indirect)?;
            self.retain_read_argument(arg);
            self.argument_access(arg, &target, args, expr_ty, v);
            self.protect_operand(arg.value.id);
            extra_arg_vals.push((arg.parameter, v));
        }
        // Transfer this range to the activation only after every argument
        // succeeded. Caller exits must not abandon owners the provider reads.
        let arg_temporaries = self.cleanup.split_off(arg_depth);

        // Plan the caller's exits before lowering any shared cleanup.
        let mut crossings = Crossings::default();
        crossings.block(caller_block);
        let early_exits = crossings.exits;

        let can_miss = !func.guaranteed_yield();
        let can_fallthrough = caller_block.exit.is_none() && caller_block.ty != Type::Never;

        // Collect all GPU registrar slots allowed to be crossed by early exits.
        let mut allowed_gpu_slots = BTreeSet::new();
        // Caller-body registrars may not have been initialized yet. Reserve
        // their identities now so the provider knows whether to carry a receipt.
        for id in crossings.gpu {
            allowed_gpu_slots.insert(self.reserve_gpu(id, span));
        }

        let mut routes: Vec<PendingRouteSpec<E::Ty>> = Vec::new();
        let mut exit_routes: BTreeMap<Exit, u32> = BTreeMap::new();

        // Either arm can resume the outer provider, but only a hit must carry
        // that exit through the inner provider's cleanup before the join.
        let caller_yields = crossings.yields > 0;
        let else_yields = otherwise.is_some_and(|e| count_yields_in_expr(e) > 0);
        let enclosing_provider_pending = self
            .provider_spec()
            .filter(|_| caller_yields || else_yields);
        let caller_pending = enclosing_provider_pending.filter(|_| caller_yields);

        if can_miss {
            routes.push(PendingRouteSpec {
                route: PendingRoute::Miss,
                payload_ty: None,
            });
        }
        // Keep the caller's tail protected across resumption, just like a
        // return payload. A forwarding yield instead carries its caller's
        // pending exit; the provider may only run cleanup after that yield.
        let body_ty = self.resolve_ty(&caller_block.ty);
        let has_value = !self.env.is_void(&body_ty);
        let normal_route = if can_fallthrough || (routes.is_empty() && early_exits.is_empty()) {
            let idx = routes.len() as u32;
            let norm_payload = caller_pending
                .map(MirTy::PendingExit)
                .or_else(|| has_value.then(|| MirTy::Value(body_ty.clone())));
            routes.push(PendingRouteSpec {
                route: PendingRoute::Normal,
                payload_ty: norm_payload,
            });
            Some(idx)
        } else {
            None
        };

        // At a fixed open site, exits to the same lexical depth have the
        // same post-resume suffix. Plan it once, before switching frames.
        let mut groups: BTreeMap<usize, EarlyCleanupGroup> = BTreeMap::new();
        for (exit, payload_ty_opt) in early_exits {
            let depth = self.exit_depth(exit);
            groups.entry(depth).or_insert_with(|| {
                let suffix = self.cleanup_plan(depth);
                allowed_gpu_slots.extend(self.cleanup_gpu_slots(&suffix, span));
                (suffix, Vec::new())
            });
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
                    .filter(|_| matches!(exit, Exit::Return | Exit::ReturnOk))
                    .map(MirTy::PendingExit)
            });
            routes.push(PendingRouteSpec {
                route: PendingRoute::Exit(exit),
                payload_ty: mir_payload,
            });
            exit_routes.insert(exit, idx);
        }

        let pending_spec = self.body.semantics.pending_specs.push(PendingExitSpec {
            routes: routes.into_boxed_slice(),
            allowed_gpu_slots,
        });

        let binding_local = self.local_map[&binding];
        let caller_body_bb = self.new_block();
        let finish_bb = self.cleanup_block();

        let open_id = self.body.semantics.opens.push(OpenPlan {
            accessor,
            type_args: type_args.into(),
            callable_args: extra_arg_vals
                .iter()
                .copied()
                .filter(|(i, _)| matches!(func.params[*i].ty, Type::Callable(_)))
                .collect(),
            binding: binding_local,
            always: acc_info.always,
            fallible: func.result_header_err.is_some(),
            target: OpenTarget::Call {
                receiver: recv_addr,
                args: extra_arg_vals.into(),
                hit: Edge::goto(caller_body_bb),
                finish: Edge::goto(finish_bb),
            },
            pending_spec,
            yield_site_count: 0,
        });
        self.body.semantics.provenance.opens.insert(open_id, span);
        // Update binding local metadata to link it to this activation.
        self.body.locals[binding_local].kind = LocalKind::ProjectionBinding {
            activation: open_id,
        };
        self.body.obligations.push(Obligation {
            scope: self.current_scope,
            kind: ObligationKind::AccessorActivation(open_id),
        });

        // Set up block parameters on caller_body and finish_bb.
        let yielded_ty = self.resolve_ty(&acc_info.ty.substitute(type_args));
        let caller_addr_param =
            self.add_block_param(caller_body_bb, MirTy::PlaceRef(yielded_ty), span);
        let represented = self.body.semantics.pending_specs[pending_spec].has_representation();
        let finish_pending_param = represented
            .then(|| self.add_block_param(finish_bb, MirTy::PendingExit(pending_spec), span));
        let provider_result_ty = self.resolve_ty(&func.call_type().substitute(type_args));
        let finish_result_param = (!self.env.is_void(&provider_result_ty)).then(|| {
            self.add_block_param(finish_bb, MirTy::Value(provider_result_ty.clone()), span)
        });

        if !P::IS_SPECIALIZED {
            let plan = self.operation(&target, args, expr_ty, Some(binding));
            self.body
                .semantics
                .ownership
                .as_mut()
                .unwrap()
                .projections
                .insert(open_id, plan);
        }
        self.terminate(Terminator::OpenAccessor(open_id));
        let saved_resumed_pending = self.active_resumed_pending;
        // Only a hit provides the projected address.
        self.switch_to(caller_body_bb);
        let binding_place = self.body.places.push(Place {
            root: binding_local,
            projections: Box::new([]),
            ty: self.body.locals[binding_local].ty.clone(),
        });
        let bind_store = self.body.semantics.stores.push(StorePlan {
            target: StoreTarget::Place(binding_place),
            value: caller_addr_param,
            op: None,
            partial_init: false,
        });
        self.emit_void(InstKind::Store(bind_store), span);
        if !P::IS_SPECIALIZED {
            let collection = (matches!(args[0].value.ty, Type::Map { .. } | Type::Deque(_))
                && args[0]
                    .value
                    .ty
                    .may_carry_view(self.program, &self.generics))
            .then(|| {
                (
                    recv_mir_place,
                    self.body.semantics.ownership.as_ref().unwrap().accesses[&recv_addr]
                        .deref_projections
                        .clone(),
                )
            });
            self.emit_void(
                InstKind::Effect(ObligationOp::BindProjection {
                    activation: open_id,
                    binding: binding_local,
                    receiver: recv_addr,
                    collection,
                }),
                span,
            );
        }

        let resume_entry_bb = self.cleanup_block();
        self.caller_projections.push(CallerProjection {
            checked_binding: binding,
            pending_spec,
            resume_entry_bb,
            exit_routes,
        });

        self.cleanup.push(CleanupAction::Resume(binding));
        let tail = self.lower_block(caller_block);
        self.cleanup.pop();
        self.caller_projections.pop();

        if let Some(value) = tail
            && !self.terminated
        {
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
                        payload: carried_outer.or_else(|| has_value.then_some(value)),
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
        let resume = self.body.semantics.resumes.push(ResumePlan {
            activation: open_id,
            site_tag: None,
            pending,
            targets: Box::new([ResumeTarget {
                site_index: 0,
                edge: Edge::with_args(finish_bb, pending.into_iter().collect::<Vec<_>>()),
            }]),
        });
        self.terminate(Terminator::Resume(resume));

        self.switch_to(finish_bb);
        if !P::IS_SPECIALIZED {
            let uses = args
                .iter()
                .map(|arg| self.operands[&arg.value.id])
                .collect();
            self.emit_void(InstKind::Effect(ObligationOp::LiveUses(uses)), span);
        }
        // All paths (including early transfers) have finished provider cleanup.
        for action in arg_temporaries.into_iter().rev() {
            if let CleanupAction::Backing(_) = action {
                self.emit_action(action, None, span);
            }
        }
        let after_bb = self.new_block();
        let mir_expr_ty = self.resolve_ty(expr_ty);
        let after_param = (!self.env.is_void(&mir_expr_ty))
            .then(|| self.add_block_param(after_bb, MirTy::Value(mir_expr_ty.clone()), span));
        if acc_info.always
            && func.result_header_err.is_some()
            && let Some(result) = after_param
            && let Some(facts) = &mut self.body.semantics.ownership
        {
            facts.accessor_results.insert(result, pending_spec);
        }
        let after_outer_pending_param = enclosing_provider_pending
            .map(|outer_spec| self.add_block_param(after_bb, MirTy::PendingExit(outer_spec), span));

        // Build dispatch arms covering every route in `pending_spec`.
        let mut dispatch_arms: Vec<DispatchArm> = Vec::new();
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
                    let (_, arms) = groups.get_mut(&self.exit_depth(*exit)).unwrap();
                    arms.push((*exit, route_index, bb));
                    let edge = if let Some(p) = finish_pending_param {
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
            pending: finish_pending_param,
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
                // Only acquisition can fail. The provider returns Result[void, E],
                // while the caller may need Result[T, E].
                let result = finish_result_param.expect("fallible provider result");
                if mir_expr_ty == provider_result_ty {
                    Some(result)
                } else {
                    let Type::Result { err, .. } = expr_ty else {
                        unreachable!()
                    };
                    let error = self.emit_val(
                        InstKind::VariantField {
                            value: result,
                            variant: VariantId::Err,
                            field: 0,
                        },
                        MirTy::Value(self.resolve_ty(err)),
                        span,
                    );
                    Some(self.emit_val(
                        InstKind::Aggregate(
                            AggregateKind::Variant(VariantId::Err),
                            Box::new([error]),
                        ),
                        MirTy::Value(mir_expr_ty.clone()),
                        span,
                    ))
                }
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
            let payload = self.pending_payload(
                pending_spec,
                normal_route.unwrap(),
                finish_pending_param,
                span,
            );
            let mut args = Vec::new();
            if has_value {
                let value = payload.expect("caller result");
                args.push(if func.result_header_err.is_some() {
                    self.emit_val(
                        InstKind::Aggregate(
                            AggregateKind::Variant(VariantId::Ok),
                            Box::new([value]),
                        ),
                        MirTy::Value(mir_expr_ty),
                        span,
                    )
                } else {
                    value
                });
            } else if let Some(result) = finish_result_param {
                args.push(result);
            }
            if let Some(outer) = enclosing_provider_pending {
                args.push(if caller_yields {
                    payload.expect("forwarded provider continuation")
                } else {
                    self.provider_pending(outer, span)
                });
            }
            self.terminate(Terminator::Goto(Edge::with_args(after_bb, args)));
            any_reaches_after = true;
        }

        // Each shared spine receives the typed pending value before any GPU drain.
        for (suffix, group) in groups.into_values() {
            let shared_cleanup_bb = self.new_block();
            let shared_pending = represented.then(|| {
                self.add_block_param(shared_cleanup_bb, MirTy::PendingExit(pending_spec), span)
            });
            // All crossed registrars were cancelled before the first resume.
            let entry = self.cleanup_chain(&suffix, shared_cleanup_bb, pending_spec, false, span);
            for (_, _, arm_bb) in &group {
                self.switch_to(*arm_bb);
                self.goto_pending(entry, self.body.blocks[*arm_bb].params.first().copied());
            }

            self.switch_to(shared_cleanup_bb);
            let current_pending = shared_pending;
            if let Some(CleanupAction::Resume(outer_binding)) = suffix
                .iter()
                .find(|s| matches!(s, CleanupAction::Resume(_)))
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
                    let payload = self.pending_payload(pending_spec, r_idx, current_pending, span);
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
                            self.pending_payload(pending_spec, r_idx, current_pending, span);
                        self.emit_final_transfer(exit, payload, span);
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

    fn pending_payload(
        &mut self,
        spec: PendingExitId,
        route_index: u32,
        pending: Option<ValueId>,
        span: Span,
    ) -> Option<ValueId> {
        let ty = self.body.semantics.pending_specs[spec].routes[route_index as usize]
            .payload_ty
            .clone()?;
        Some(self.emit_val(
            InstKind::ExtractPendingPayload {
                pending: pending.expect("represented payload"),
                spec,
                route_index,
            },
            ty,
            span,
        ))
    }

    fn run_defer(&mut self, id: DeferId, pending: Option<ValueId>) {
        if let Some((expr, depth)) = self.defers.get(&id).cloned() {
            let inner = self.gpu_scopes.split_off(depth);
            let outer = self.defer_pending;
            self.defer_pending = pending.or(outer);
            self.full_expression(expr.span, |this| this.lower_expr(&expr));
            self.defer_pending = outer;
            self.gpu_scopes.extend(inner);
        }
    }

    fn emit_normal_cleanup(&mut self, depth: usize, span: Span) {
        for action in self.cleanup_plan(depth) {
            if self.terminated {
                break;
            }
            self.emit_action(action, None, span);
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
        steps: &[CleanupAction],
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
                Drain(reg) if prepare_crossings => Some(*reg),
                _ => None,
            })
            .collect();
        for &step in steps {
            actions.push(match step {
                Resume(_) => break,
                // A path-local SSA value cannot dominate the far side of a
                // shared cancellation prefix.
                Release(value) if !scopes.is_empty() => {
                    let place = self.spill_temp(value, span);
                    Drop(self.body.places[place].root)
                }
                action => action,
            });
        }
        // Do not route a path-local use through a shared cancellation
        // selector: the value would not dominate the other incoming paths.
        let path_local = actions.iter().any(|a| matches!(a, Keep(_) | Step(..)));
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
            self.emit_action(action, p, span);
            self.goto_pending(next, p);
            self.cleanup_blocks.insert(key, bb);
            next = bb;
        }
        if !scopes.is_empty() {
            let dispatch_key = if path_local { next } else { target };
            next = self.cancel_chain(&scopes, spec, dispatch_key, next, span);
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

    fn reserve_gpu(&mut self, id: usize, span: Span) -> LocalId {
        if let Some(&slot) = self.reserved_gpu.get(&id) {
            return slot;
        }
        let slot = self.alloc_gpu(id, span);
        self.reserved_gpu.insert(id, slot);
        slot
    }

    // A deferred block can introduce a registrar only when cleanup runs.
    // Reserve its identity before deciding whether the exit needs a receipt.
    fn cleanup_gpu_slots(&mut self, steps: &[CleanupAction], span: Span) -> BTreeSet<LocalId> {
        let mut slots = BTreeSet::new();
        for step in steps {
            match step {
                CleanupAction::Gpu(slot) => {
                    slots.insert(*slot);
                }
                CleanupAction::Defer(id) => {
                    let mut scan = Crossings {
                        deferred: true,
                        ..Default::default()
                    };
                    scan.expr(&self.defers[id].0);
                    for id in scan.gpu {
                        slots.insert(self.reserve_gpu(id, span));
                    }
                }
                _ => {}
            }
        }
        slots
    }

    fn alloc_gpu(&mut self, id: usize, span: Span) -> LocalId {
        self.alloc_temp_local(
            &format!("__gpu_scope_{id}"),
            self.env.ptr_ty(),
            LocalKind::GpuRegistrar { scope_id: id },
            span,
        )
    }

    fn lower_exit_transfer(
        &mut self,
        exit: Exit,
        payload: Option<ValueId>,
        payload_ty: Option<&Type>,
        span: Span,
    ) {
        // Local loop transfers carry SSA values, not callable publications.
        if !matches!(exit, Exit::Break(_) | Exit::Continue(_))
            && let Some(facts) = &mut self.body.semantics.ownership
        {
            facts.exits.insert(self.current, (exit, payload, span));
        }
        let steps = self.cleanup_plan(self.exit_depth(exit));
        let gpu_slots_crossed = self.cleanup_gpu_slots(&steps, span);
        let projection = steps.iter().find_map(|s| match s {
            CleanupAction::Resume(id) => self
                .caller_projections
                .iter()
                .rev()
                .find(|p| p.checked_binding == *id),
            _ => None,
        });

        let (spec, target, route_index) = if let Some(p) = projection {
            let spec = p.pending_spec;
            // The provider's pending ABI was fixed before lowering this block.
            debug_assert!(
                gpu_slots_crossed
                    .is_subset(&self.body.semantics.pending_specs[spec].allowed_gpu_slots)
            );
            (spec, p.resume_entry_bb, p.exit_routes[&exit])
        } else {
            if steps.is_empty() {
                return self.emit_final_transfer(exit, payload, span);
            }
            // StorageDead-only exits need no PendingExit or shared cleanup
            // chain; keep a single-predecessor exit block inside the current
            // structured region so SPIR-V never gets cross-selection jumps,
            // while still running `facts.exits` on `self.current` before
            // `StorageDead`.
            if steps.iter().all(|s| matches!(s, CleanupAction::Dead(_))) {
                let dead_bb = self.new_block();
                self.terminate(Terminator::Goto(Edge::goto(dead_bb)));
                self.switch_to(dead_bb);
                for step in steps {
                    self.emit_action(step, None, span);
                }
                return self.emit_final_transfer(exit, payload, span);
            }
            let loop_target = match exit {
                Exit::Break(id) => Some(self.loops[&id].merge),
                Exit::Continue(id) => Some(self.loops[&id].continuing),
                _ => None,
            };
            let key = ExitKey {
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
        let entry = self.cleanup_chain(&steps, target, spec, true, span);
        self.goto_pending(entry, pending);
    }

    fn emit_final_transfer(&mut self, exit: Exit, mut payload: Option<ValueId>, span: Span) {
        if let Some(spec) = self.provider_spec()
            && let Some(v) = payload
            && self.body.values[v].ty == MirTy::PendingExit(spec)
        {
            self.active_resumed_pending = Some((spec, v));
            payload = None;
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

fn count_yields_in_block(block: &CheckedBlock) -> usize {
    let mut scan = Crossings::default();
    scan.block(block);
    scan.yields
}

fn count_yields_in_expr(expr: &CheckedExpr) -> usize {
    let mut scan = Crossings::default();
    scan.expr(expr);
    scan.yields
}

#[derive(Default)]
struct Crossings {
    exits: BTreeMap<Exit, Option<Type>>,
    loops: BTreeSet<LoopId>,
    gpu: BTreeSet<usize>,
    count: usize,
    yields: usize,
    deferred: bool,
    registrar: Option<usize>,
    shallow: bool,
}

// Use the first admission's checked identity for the registrar. This also
// works for cloned defers, where a block address would not be stable.
fn gpu_registrar(block: &CheckedBlock) -> Option<usize> {
    let mut scan = Crossings {
        shallow: true,
        ..Default::default()
    };
    scan.contents(block);
    scan.registrar
}

impl Crossings {
    fn record(&mut self, exit: Exit, ty: Option<&Type>) {
        if self.shallow
            || matches!(exit, Exit::Break(id) | Exit::Continue(id) if self.loops.contains(&id))
        {
            return;
        }
        self.count += 1;
        self.exits.entry(exit).or_insert_with(|| ty.cloned());
    }

    fn block(&mut self, block: &CheckedBlock) {
        if self.shallow {
            return;
        }
        let outer = self.registrar.take();
        let before = self.count;
        self.contents(block);
        // Count sites, not distinct routes: sibling blocks can both return.
        if self.deferred || self.count != before {
            self.gpu.extend(self.registrar);
        }
        self.registrar = outer;
    }

    fn contents(&mut self, block: &CheckedBlock) {
        for stmt in &block.statements {
            match stmt {
                CheckedStmt::Bind {
                    value, otherwise, ..
                } => {
                    self.expr(value);
                    if let Some(b) = otherwise {
                        self.block(b);
                    }
                }
                CheckedStmt::Assign { place, value, .. } => {
                    self.expr(value);
                    self.place(place);
                }
                CheckedStmt::Defer(_, value) => {
                    let outer = self.deferred;
                    self.deferred = true;
                    self.expr(value);
                    self.deferred = outer;
                }
                CheckedStmt::Expression(value) => self.expr(value),
                CheckedStmt::Yield(value) | CheckedStmt::YieldIfPresent(value) => {
                    self.yields += 1;
                    self.expr(value);
                }
            }
        }
        if let Some(tail) = &block.tail {
            self.expr(tail);
        }
        if let Some(exit) = block.exit {
            self.record(exit, block.tail.as_ref().map(|t| &t.ty));
        }
    }

    fn place(&mut self, place: &CheckedPlace) {
        for proj in &place.projections {
            if let Projection::Index(e) = proj {
                self.expr(e);
            }
        }
    }

    fn condition(&mut self, cond: &CheckedCondition) {
        match cond {
            CheckedCondition::Value(e) | CheckedCondition::Let(_, e) => self.expr(e),
            CheckedCondition::Comptime(_) => {}
        }
    }

    fn expr(&mut self, expr: &CheckedExpr) {
        match &expr.kind {
            Expr::Block(b) => self.block(b),
            Expr::Scope { deadline, body, .. } => {
                if let Some(d) = deadline {
                    self.expr(d);
                }
                self.block(body);
            }
            Expr::Spawn {
                registrar, task, ..
            } => {
                self.expr(registrar);
                self.expr(task);
            }
            Expr::Place(p) => self.place(p),
            Expr::Tuple(xs) | Expr::Array(xs) => {
                for e in xs {
                    self.expr(e);
                }
            }
            Expr::Record(_, xs) | Expr::Variant(_, xs) => {
                for (_, e) in xs {
                    self.expr(e);
                }
            }
            Expr::Range { start, end, .. } => {
                for e in start.iter().chain(end) {
                    self.expr(e);
                }
            }
            Expr::Closure(xs) => {
                for c in xs {
                    self.expr(&c.value);
                }
            }
            Expr::If(cond, then_b, else_e) => {
                self.condition(cond);
                self.block(then_b);
                if let Some(e) = else_e {
                    self.expr(e);
                }
            }
            Expr::Match(s, arms) => {
                self.expr(s);
                for arm in arms {
                    if let Some(g) = &arm.guard {
                        self.expr(g);
                    }
                    self.expr(&arm.body);
                }
            }
            Expr::Loop(id, head, body) => {
                self.loops.insert(*id);
                match &**head {
                    CheckedLoopHead::Expanded(xs) => {
                        for b in xs {
                            self.block(b);
                        }
                    }
                    CheckedLoopHead::For(_, e) | CheckedLoopHead::ComptimeFor(_, e) => self.expr(e),
                    CheckedLoopHead::While(c) | CheckedLoopHead::Cursor(c) => self.condition(c),
                    CheckedLoopHead::Loop => {}
                }
                self.block(body);
                self.loops.remove(id);
            }
            Expr::WithProjection {
                args,
                body,
                otherwise,
                ..
            } => {
                for a in args {
                    self.expr(&a.value);
                }
                self.block(body);
                if let Some(e) = otherwise {
                    self.expr(e);
                }
            }
            Expr::Propagate { value, failure } => {
                self.expr(value);
                let err_ty = match &value.ty {
                    Type::Result { err, .. } => Some(err.as_ref()),
                    _ => None,
                };
                if let Some(exit) = failure {
                    self.record(*exit, err_ty);
                }
            }
            Expr::Catch(v, arm) => {
                self.expr(v);
                if let Some(g) = &arm.guard {
                    self.expr(g);
                }
                self.expr(&arm.body);
            }
            Expr::Coalesce(a, b) | Expr::Binary(_, a, b) => {
                self.expr(a);
                self.expr(b);
            }
            Expr::Project(a, proj) => {
                self.expr(a);
                if let Projection::Index(e) = proj {
                    self.expr(e);
                }
            }
            Expr::Unary(_, a) | Expr::Repeat(a, _) => self.expr(a),
            Expr::Call(target, args) => {
                match target {
                    CallTarget::Callable { callee, .. } => self.expr(callee),
                    CallTarget::Builtin(
                        BuiltinOp::Gpu(GpuOp::Download | GpuOp::Submit(_))
                        | BuiltinOp::GpuSubmit(..),
                    ) => {
                        self.registrar.get_or_insert(expr.id.0);
                    }
                    _ => {}
                }
                for a in args {
                    self.expr(&a.value);
                }
            }
            Expr::Transfer { exit, value } => {
                if let Some(v) = value {
                    self.expr(v);
                }
                self.record(*exit, value.as_ref().map(|v| &v.ty));
            }
            Expr::Literal(_)
            | Expr::Const(_)
            | Expr::ConstParam(_)
            | Expr::ConstValue(_)
            | Expr::FunctionAddress(..) => {}
        }
    }
}
