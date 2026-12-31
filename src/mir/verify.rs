//! MIR structural, SSA, semantic-table, continuation, drain, and region verifier.

use super::{
    BlockId, Body, Edge, Idx, InstKind, LocalId, LocalKind, MirTy, MirTypeEnv, ObligationOp,
    OpenId, OpenTarget, PendingExitId, Phase, Region, Structure, Terminator, ValueId, ValueKind,
};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;
mod flow;
mod intrinsics;
mod refs;
mod signatures;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifyError {
    pub kind: VerifyErrorKind,
    pub block: Option<BlockId>,
    pub message: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerifyErrorKind {
    InvalidCfg,
    SsaViolation,
    TypeMismatch,
    MissingSemanticPlan,
    ActivationAffinity,
    PendingExitViolation,
    DrainViolation,
    StructuredRegionViolation,
}

impl fmt::Display for VerifyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.block {
            Some(bb) => write!(f, "[{:?}] bb{}: {}", self.kind, bb.0, self.message),
            None => write!(f, "[{:?}] {}", self.kind, self.message),
        }
    }
}

impl std::error::Error for VerifyError {}

pub type VerifyResult = std::result::Result<(), Vec<VerifyError>>;

pub struct VerifyContext<'e, E: MirTypeEnv> {
    pub env: &'e E,
    pub require_structured: bool,
}

impl<'e, E: MirTypeEnv> VerifyContext<'e, E> {
    pub fn new(env: &'e E) -> Self {
        Self {
            env,
            require_structured: false,
        }
    }

    pub fn structured(env: &'e E) -> Self {
        Self {
            env,
            require_structured: true,
        }
    }
}

pub trait Verify<E: MirTypeEnv> {
    fn verify(&self, context: &VerifyContext<'_, E>) -> VerifyResult;
}

impl<E: MirTypeEnv, P: Phase> Verify<E> for Body<E::Ty, P> {
    fn verify(&self, context: &VerifyContext<'_, E>) -> VerifyResult {
        let mut v = BodyVerifier {
            body: self,
            env: context.env,
            require_structured: context.require_structured,
            errors: Vec::new(),
        };
        v.run();
        if v.errors.is_empty() {
            Ok(())
        } else {
            Err(v.errors)
        }
    }
}

impl<E: MirTypeEnv, P: Phase> Verify<E> for super::StructuredBody<E::Ty, P> {
    fn verify(&self, context: &VerifyContext<'_, E>) -> VerifyResult {
        let ctx = VerifyContext {
            env: context.env,
            require_structured: true,
        };
        self.0.verify(&ctx)
    }
}

impl<E: MirTypeEnv, P: Phase> Verify<E> for super::HostBody<E::Ty, P> {
    fn verify(&self, context: &VerifyContext<'_, E>) -> VerifyResult {
        if !matches!(self.0.structure, Structure::General) {
            return Err(vec![VerifyError {
                kind: VerifyErrorKind::StructuredRegionViolation,
                block: None,
                message: "HostBody must have Structure::General".into(),
            }]);
        }
        let ctx = VerifyContext {
            env: context.env,
            require_structured: false,
        };
        self.0.verify(&ctx)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum ActivationState {
    Inactive,
    ProviderPreYield,
    CallerYielded(u32),
    ProjectionEnded(u32),
    ProviderResumed,
}

struct BodyVerifier<'a, E: MirTypeEnv, P: Phase> {
    body: &'a Body<E::Ty, P>,
    env: &'a E,
    require_structured: bool,
    errors: Vec<VerifyError>,
}

impl<E: MirTypeEnv, P: Phase> BodyVerifier<'_, E, P> {
    fn err(&mut self, kind: VerifyErrorKind, block: Option<BlockId>, message: impl Into<String>) {
        self.errors.push(VerifyError {
            kind,
            block,
            message: message.into(),
        });
    }

    fn run(&mut self) {
        if self.body.blocks.is_empty() {
            self.err(
                VerifyErrorKind::InvalidCfg,
                None,
                "MIR body must contain at least one block",
            );
            return;
        }
        if self.body.entry.index() >= self.body.blocks.len() {
            self.err(
                VerifyErrorKind::InvalidCfg,
                None,
                format!("entry block bb{} out of bounds", self.body.entry.0),
            );
            return;
        }
        if !self.body.blocks[self.body.entry].params.is_empty() {
            self.err(
                VerifyErrorKind::SsaViolation,
                Some(self.body.entry),
                "entry block must not declare block parameters (function inputs live in LocalKind::Param)",
            );
        }

        // 1. Validate semantic table references and CFG edges before dominance.
        if let Err((kind, msg)) = refs::validate(self.body, self.env) {
            self.err(kind, None, msg);
            return;
        }
        if !self.errors.is_empty() {
            return;
        }

        // 2. Compute reachability, RPO, predecessors, and immediate dominators.
        let dom = Dominators::compute(self.body);

        // 3. Verify value definition uniqueness and SSA dominance + edge types.
        self.verify_ssa(&dom);

        // 4. Verify instruction & terminator semantic completeness, types, and GPU drain rules.
        self.verify_instructions_and_drains(&dom);
        self.verify_flow(&dom);

        // 5. Verify accessor activation affinity and continuation proofs.
        self.verify_activations(&dom);

        // 6. Verify structured regions if required or present.
        self.verify_structure(&dom);
    }

    fn verify_ssa(&mut self, dom: &Dominators) {
        let mut defined = BTreeMap::<ValueId, (BlockId, Option<usize>)>::new();
        for (bb, block) in self.body.blocks.iter_enumerated() {
            for (param_idx, &val) in block.params.iter().enumerate() {
                if defined.insert(val, (bb, None)).is_some() {
                    self.err(
                        VerifyErrorKind::SsaViolation,
                        Some(bb),
                        format!("duplicate definition of SSA value v{}", val.0),
                    );
                }
                let def = &self.body.values[val];
                if def.kind
                    != (ValueKind::BlockParam {
                        block: bb,
                        index: param_idx as u32,
                    })
                {
                    self.err(
                        VerifyErrorKind::SsaViolation,
                        Some(bb),
                        format!(
                            "ValueDef for block param v{} does not match bb{}[{param_idx}]",
                            val.0, bb.0
                        ),
                    );
                }
            }
            for (inst_pos, inst) in block.instructions.iter().enumerate() {
                if let Some(val) = inst.result {
                    if defined.insert(val, (bb, Some(inst_pos))).is_some() {
                        self.err(
                            VerifyErrorKind::SsaViolation,
                            Some(bb),
                            format!("duplicate definition of SSA value v{}", val.0),
                        );
                    }
                    let def = &self.body.values[val];
                    if def.kind
                        != (ValueKind::Inst {
                            block: bb,
                            inst: inst.id,
                        })
                    {
                        self.err(
                            VerifyErrorKind::SsaViolation,
                            Some(bb),
                            format!(
                                "ValueDef for instruction result v{} does not match bb{} inst {}",
                                val.0, bb.0, inst.id.0
                            ),
                        );
                    }
                }
            }
        }

        for (bb, block) in self.body.blocks.iter_enumerated() {
            if !dom.is_reachable(bb) {
                continue;
            }
            for (inst_pos, inst) in block.instructions.iter().enumerate() {
                for used in inst_uses(self.body, &inst.kind) {
                    self.check_dominates(dom, &defined, used, bb, Some(inst_pos));
                }
                if !P::IS_SPECIALIZED
                    && matches!(
                        inst.kind,
                        InstKind::Device(crate::mir::DeviceInst::Barrier { .. })
                    )
                {
                    if let Some(&receiver) = self
                        .body
                        .semantics
                        .provenance
                        .barrier_receivers
                        .get(&inst.id)
                    {
                        self.check_dominates(dom, &defined, receiver, bb, Some(inst_pos));
                    } else {
                        self.err(
                            VerifyErrorKind::SsaViolation,
                            Some(bb),
                            "generic barrier has no workgroup receiver",
                        );
                    }
                }
            }
            for used in term_uses(self.body, &block.terminator) {
                self.check_dominates(dom, &defined, used, bb, None);
            }
            for edge in block.terminator.edges(&self.body.semantics) {
                self.check_edge(dom, &defined, bb, edge);
            }
        }
    }

    fn check_dominates(
        &mut self,
        dom: &Dominators,
        defined: &BTreeMap<ValueId, (BlockId, Option<usize>)>,
        val: ValueId,
        use_block: BlockId,
        use_inst_pos: Option<usize>,
    ) {
        let Some(&(def_block, def_pos)) = defined.get(&val) else {
            self.err(
                VerifyErrorKind::SsaViolation,
                Some(use_block),
                format!("use of undefined SSA value v{}", val.0),
            );
            return;
        };
        if def_block == use_block {
            let valid = match (def_pos, use_inst_pos) {
                (None, _) => true,       // block param dominates everything in its block
                (Some(_), None) => true, // instruction dominates terminator
                (Some(d), Some(u)) => d < u,
            };
            if !valid {
                self.err(
                    VerifyErrorKind::SsaViolation,
                    Some(use_block),
                    format!(
                        "SSA value v{} used before its definition in bb{}",
                        val.0, use_block.0
                    ),
                );
            }
        } else if !dom.dominates(def_block, use_block) {
            self.err(
                VerifyErrorKind::SsaViolation,
                Some(use_block),
                format!(
                    "SSA value v{} defined in bb{} does not dominate use in bb{}",
                    val.0, def_block.0, use_block.0
                ),
            );
        }
    }

    // Widen only the contract of a copied pointer, never the type of storage
    // reached through a reference. The representation and invocation ABI agree.
    fn accepts_value(&self, expected: &E::Ty, actual: &MirTy<E::Ty>) -> bool {
        matches!(actual, MirTy::Value(src) if src == expected
            || self.env.checked_type(expected).widens_pointer(self.env.checked_type(src)))
    }

    fn check_edge(
        &mut self,
        dom: &Dominators,
        defined: &BTreeMap<ValueId, (BlockId, Option<usize>)>,
        pred: BlockId,
        edge: &Edge,
    ) {
        let target = &self.body.blocks[edge.target];
        // Generic suspension edges supply implicit results. Their signatures
        // are checked against the corresponding activation below.
        if !P::IS_SPECIALIZED
            && matches!(
                self.body.blocks[pred].terminator,
                Terminator::OpenAccessor(_) | Terminator::Yield { .. } | Terminator::Resume(_)
            )
        {
            return;
        }
        if edge.arguments.len() != target.params.len() {
            self.err(
                VerifyErrorKind::SsaViolation,
                Some(pred),
                format!(
                    "edge bb{} -> bb{} supplies {} arguments, target expects {}",
                    pred.0,
                    edge.target.0,
                    edge.arguments.len(),
                    target.params.len()
                ),
            );
            return;
        }
        for (&arg, &param) in edge.arguments.iter().zip(&target.params) {
            self.check_dominates(dom, defined, arg, pred, None);
            let actual = &self.body.values[arg].ty;
            let expected = &self.body.values[param].ty;
            if actual != expected
                && !matches!(expected, MirTy::Value(dst) if self.accepts_value(dst, actual))
            {
                self.err(
                    VerifyErrorKind::TypeMismatch,
                    Some(pred),
                    format!(
                        "edge bb{} -> bb{} passes v{} ({:?}) for parameter v{} ({:?})",
                        pred.0,
                        edge.target.0,
                        arg.0,
                        self.body.values[arg].ty,
                        param.0,
                        self.body.values[param].ty
                    ),
                );
            }
        }
    }

    fn verify_instructions_and_drains(&mut self, dom: &Dominators) {
        let sem = &self.body.semantics;
        for (bb, block) in self.body.blocks.iter_enumerated() {
            for inst in &block.instructions {
                if !self.valid_signature(inst, bb, dom) {
                    self.err(
                        VerifyErrorKind::TypeMismatch,
                        Some(bb),
                        format!(
                            "invalid signature {:?} {:?} -> {:?}",
                            inst.kind,
                            inst_uses(self.body, &inst.kind)
                                .into_iter()
                                .map(|v| &self.body.values[v].ty)
                                .collect::<Vec<_>>(),
                            inst.result.map(|v| &self.body.values[v].ty)
                        ),
                    );
                }
                match &inst.kind {
                    InstKind::BeginExit {
                        site,
                        spec,
                        route_index,
                        payload,
                    } => {
                        if sem.exit_sites.get(*site).is_none() {
                            self.err(
                                VerifyErrorKind::MissingSemanticPlan,
                                Some(bb),
                                format!("missing ExitSite({})", site.0),
                            );
                        }
                        let Some(pending_spec) = sem.pending_specs.get(*spec) else {
                            self.err(
                                VerifyErrorKind::PendingExitViolation,
                                Some(bb),
                                format!("missing PendingExitSpec({})", spec.0),
                            );
                            continue;
                        };
                        let Some(route) = pending_spec.routes.get(*route_index as usize) else {
                            self.err(
                                VerifyErrorKind::PendingExitViolation,
                                Some(bb),
                                format!(
                                    "BeginExit route_index {} out of bounds for spec {} (len {})",
                                    route_index,
                                    spec.0,
                                    pending_spec.routes.len()
                                ),
                            );
                            continue;
                        };
                        if matches!(route.route,super::PendingRoute::Exit(e) if e!=sem.exit_sites[*site].exit)
                            || !pending_spec.has_representation()
                        {
                            self.err(
                                VerifyErrorKind::PendingExitViolation,
                                Some(bb),
                                "BeginExit exit-site/route mismatch or empty singleton",
                            );
                        }
                        match (&route.payload_ty, payload) {
                            (Some(expected), Some(val)) => {
                                if self.body.values[*val].ty != *expected {
                                    self.err(
                                        VerifyErrorKind::PendingExitViolation,
                                        Some(bb),
                                        format!(
                                            "BeginExit payload v{} has type {:?}, expected {:?}",
                                            val.0, self.body.values[*val].ty, expected
                                        ),
                                    );
                                }
                            }
                            (None, None) => {}
                            (Some(_), None) => {
                                self.err(
                                    VerifyErrorKind::PendingExitViolation,
                                    Some(bb),
                                    format!("BeginExit route {} requires a payload", route_index),
                                );
                            }
                            (None, Some(_)) => {
                                self.err(
                                    VerifyErrorKind::PendingExitViolation,
                                    Some(bb),
                                    format!(
                                        "BeginExit route {} must not carry a payload",
                                        route_index
                                    ),
                                );
                            }
                        }
                        if let Some(res) = inst.result {
                            if self.body.values[res].ty != MirTy::PendingExit(*spec) {
                                self.err(
                                    VerifyErrorKind::PendingExitViolation,
                                    Some(bb),
                                    format!(
                                        "BeginExit result v{} must have type PendingExit({})",
                                        res.0, spec.0
                                    ),
                                );
                            }
                        } else {
                            self.err(
                                VerifyErrorKind::PendingExitViolation,
                                Some(bb),
                                "BeginExit must define a result SSA value",
                            );
                        }
                    }
                    InstKind::PrepareCrossing { pending, scope } => {
                        let MirTy::PendingExit(spec) = self.body.values[*pending].ty else {
                            self.err(
                                VerifyErrorKind::PendingExitViolation,
                                Some(bb),
                                format!(
                                    "PrepareCrossing operand v{} must be a PendingExit, got {:?}",
                                    pending.0, self.body.values[*pending].ty
                                ),
                            );
                            continue;
                        };
                        match self.body.locals.get(*scope) {
                            Some(local) if local.kind == LocalKind::ScopeRegistrar => {}
                            _ => self.err(
                                VerifyErrorKind::PendingExitViolation,
                                Some(bb),
                                format!(
                                    "PrepareCrossing scope l{} is not a ScopeRegistrar",
                                    scope.0
                                ),
                            ),
                        }
                        if inst.result.map(|r| &self.body.values[r].ty)
                            != Some(&MirTy::PendingExit(spec))
                        {
                            self.err(
                                VerifyErrorKind::PendingExitViolation,
                                Some(bb),
                                format!(
                                    "PrepareCrossing must produce a PendingExit({}) value",
                                    spec.0
                                ),
                            );
                        }
                    }
                    InstKind::ForwardPending {
                        pending,
                        from_spec,
                        to_spec,
                        route_map,
                    } => {
                        if self.body.values[*pending].ty != MirTy::PendingExit(*from_spec) {
                            self.err(
                                VerifyErrorKind::PendingExitViolation,
                                Some(bb),
                                format!(
                                    "ForwardPending operand v{} must have type PendingExit({})",
                                    pending.0, from_spec.0
                                ),
                            );
                        }
                        let (Some(from), Some(to)) = (
                            sem.pending_specs.get(*from_spec),
                            sem.pending_specs.get(*to_spec),
                        ) else {
                            self.err(
                                VerifyErrorKind::PendingExitViolation,
                                Some(bb),
                                "ForwardPending references missing PendingExitSpec",
                            );
                            continue;
                        };
                        let mut sources = BTreeSet::new();
                        if route_map.is_empty()
                            || !route_map.iter().all(|(i, _)| sources.insert(*i))
                        {
                            self.err(
                                VerifyErrorKind::PendingExitViolation,
                                Some(bb),
                                "empty or duplicate ForwardPending route map",
                            );
                        }
                        for &(src, dst) in route_map {
                            let (Some(s_route), Some(d_route)) =
                                (from.routes.get(src as usize), to.routes.get(dst as usize))
                            else {
                                self.err(
                                    VerifyErrorKind::PendingExitViolation,
                                    Some(bb),
                                    format!(
                                        "ForwardPending route mapping {src}->{dst} out of bounds"
                                    ),
                                );
                                continue;
                            };
                            if s_route != d_route {
                                self.err(
                                    VerifyErrorKind::PendingExitViolation,
                                    Some(bb),
                                    format!(
                                        "ForwardPending route {src}->{dst} identity or payload type mismatch"
                                    ),
                                );
                            }
                        }
                        if inst.result.map(|r| &self.body.values[r].ty)
                            != Some(&MirTy::PendingExit(*to_spec))
                        {
                            self.err(
                                VerifyErrorKind::PendingExitViolation,
                                Some(bb),
                                format!(
                                    "ForwardPending result must have type PendingExit({})",
                                    to_spec.0
                                ),
                            );
                        }
                    }
                    InstKind::ExtractPendingPayload {
                        pending,
                        spec,
                        route_index,
                    } => {
                        if self.body.values[*pending].ty != MirTy::PendingExit(*spec) {
                            self.err(
                                VerifyErrorKind::PendingExitViolation,
                                Some(bb),
                                format!(
                                    "ExtractPendingPayload operand v{} must have type PendingExit({})",
                                    pending.0, spec.0
                                ),
                            );
                        }
                        let Some(pending_spec) = sem.pending_specs.get(*spec) else {
                            self.err(
                                VerifyErrorKind::PendingExitViolation,
                                Some(bb),
                                format!("missing PendingExitSpec({})", spec.0),
                            );
                            continue;
                        };
                        match pending_spec.routes.get(*route_index as usize) {
                            Some(route) => match (&route.payload_ty, inst.result) {
                                (Some(expected), Some(res)) => {
                                    if self.body.values[res].ty != *expected {
                                        self.err(
                                            VerifyErrorKind::PendingExitViolation,
                                            Some(bb),
                                            "ExtractPendingPayload result type mismatch",
                                        );
                                    }
                                }
                                _ => self.err(
                                    VerifyErrorKind::PendingExitViolation,
                                    Some(bb),
                                    "ExtractPendingPayload requires non-void route payload and result",
                                ),
                            },
                            None => self.err(
                                VerifyErrorKind::PendingExitViolation,
                                Some(bb),
                                "ExtractPendingPayload route_index out of bounds",
                            ),
                        }
                    }
                    InstKind::IsVariant { .. } => {
                        if let Some(res) = inst.result
                            && self.body.values[res].ty != MirTy::Value(self.env.bool_ty())
                        {
                            self.err(
                                VerifyErrorKind::TypeMismatch,
                                Some(bb),
                                "IsVariant must produce a bool",
                            );
                        }
                    }
                    InstKind::Effect(ObligationOp::DrainGpu { slot, pending }) => {
                        self.verify_drain(bb, *slot, *pending);
                    }
                    InstKind::Effect(ObligationOp::InitGpuScope { slot }) => {
                        if !matches!(
                            self.body.locals.get(*slot).map(|l| l.kind),
                            Some(LocalKind::GpuRegistrar { .. })
                        ) {
                            self.err(
                                VerifyErrorKind::DrainViolation,
                                Some(bb),
                                format!("InitGpuScope local l{} is not a GpuRegistrar", slot.0),
                            );
                        }
                    }
                    InstKind::Effect(
                        ObligationOp::EnterScope { registrar, .. }
                        | ObligationOp::CancelScope { registrar }
                        | ObligationOp::DrainScope { registrar },
                    ) => {
                        if !matches!(
                            self.body.locals.get(*registrar).map(|l| l.kind),
                            Some(LocalKind::ScopeRegistrar)
                        ) {
                            self.err(
                                VerifyErrorKind::MissingSemanticPlan,
                                Some(bb),
                                format!("scope op local l{} is not a ScopeRegistrar", registrar.0),
                            );
                        }
                    }
                    InstKind::Effect(
                        ObligationOp::DropLocal { local } | ObligationOp::StorageDead { local },
                    ) if self.body.locals.get(*local).is_none() => {
                        self.err(
                            VerifyErrorKind::MissingSemanticPlan,
                            Some(bb),
                            format!("local l{} out of bounds", local.0),
                        );
                    }
                    _ => {}
                }
            }

            // Terminator type checks
            match &block.terminator {
                Terminator::Branch { condition, .. } => {
                    if self.body.values[*condition].ty != MirTy::Value(self.env.bool_ty()) {
                        self.err(
                            VerifyErrorKind::TypeMismatch,
                            Some(bb),
                            format!(
                                "Branch condition v{} must be bool, got {:?}",
                                condition.0, self.body.values[*condition].ty
                            ),
                        );
                    }
                }
                Terminator::Yield { address, resume } => {
                    let provider = sem.provider.as_ref().unwrap();
                    if self.body.values[*address].ty != MirTy::PlaceRef(provider.yielded_ty.clone())
                        || !resume.arguments.is_empty()
                        || !matches!(self.body.blocks[resume.target].params.as_slice(), [v] if self.body.values[*v].ty == MirTy::PendingExit(provider.pending_spec))
                    {
                        self.err(
                            VerifyErrorKind::ActivationAffinity,
                            Some(bb),
                            "invalid standalone yield",
                        );
                    }
                }
                Terminator::Complete { pending, .. }
                    if self.body.values[*pending].ty
                        != MirTy::PendingExit(sem.provider.as_ref().unwrap().pending_spec) =>
                {
                    self.err(
                        VerifyErrorKind::ActivationAffinity,
                        Some(bb),
                        "invalid provider completion",
                    )
                }
                Terminator::Return(val) | Terminator::Complete { result: val, .. } => match val {
                    Some(v) => {
                        if !self.accepts_value(&self.body.return_ty, &self.body.values[*v].ty) {
                            self.err(
                                VerifyErrorKind::TypeMismatch,
                                Some(bb),
                                format!(
                                    "Return value v{} has type {:?}, expected {:?}",
                                    v.0, self.body.values[*v].ty, self.body.return_ty
                                ),
                            );
                        }
                    }
                    None => {
                        if !self.env.is_void(&self.body.return_ty) {
                            self.err(
                                VerifyErrorKind::TypeMismatch,
                                Some(bb),
                                "void Return in non-void function",
                            );
                        }
                    }
                },
                Terminator::DispatchPending(id) => {
                    let plan = &sem.dispatches[*id];
                    let Some(spec) = sem.pending_specs.get(plan.spec) else {
                        self.err(
                            VerifyErrorKind::PendingExitViolation,
                            Some(bb),
                            format!(
                                "DispatchPending references missing PendingExitSpec({})",
                                plan.spec.0
                            ),
                        );
                        continue;
                    };
                    if spec.is_empty_singleton() && plan.pending.is_some() {
                        self.err(
                            VerifyErrorKind::PendingExitViolation,
                            Some(bb),
                            "empty singleton has an operand",
                        );
                    }
                    if spec.has_representation() {
                        match plan.pending {
                            Some(val) if self.body.values[val].ty == MirTy::PendingExit(plan.spec) => {}
                            Some(val) => self.err(
                                VerifyErrorKind::PendingExitViolation,
                                Some(bb),
                                format!(
                                    "DispatchPending operand v{} has type {:?}, expected PendingExit({})",
                                    val.0, self.body.values[val].ty, plan.spec.0
                                ),
                            ),
                            None => self.err(
                                VerifyErrorKind::PendingExitViolation,
                                Some(bb),
                                format!(
                                    "multi-route DispatchPending for spec {} requires a PendingExit operand",
                                    plan.spec.0
                                ),
                            ),
                        }
                    }
                    let mut seen = BTreeSet::new();
                    for arm in &plan.arms {
                        if arm.route_index as usize >= spec.routes.len() {
                            self.err(
                                VerifyErrorKind::PendingExitViolation,
                                Some(bb),
                                format!(
                                    "DispatchPending arm route {} out of bounds for spec {}",
                                    arm.route_index, plan.spec.0
                                ),
                            );
                        } else if !seen.insert(arm.route_index) {
                            self.err(
                                VerifyErrorKind::PendingExitViolation,
                                Some(bb),
                                format!(
                                    "duplicate DispatchPending arm for route {}",
                                    arm.route_index
                                ),
                            );
                        }
                    }
                    if seen.is_empty() {
                        self.err(
                            VerifyErrorKind::PendingExitViolation,
                            Some(bb),
                            format!(
                                "DispatchPending for spec {} handles {} of {} routes",
                                plan.spec.0,
                                seen.len(),
                                spec.routes.len()
                            ),
                        );
                    }
                }
                _ => {}
            }
        }
    }

    /// `verify_drain`: GPU drain requires either no pending exit (`Normal`) or
    /// a strictly dominating typed `PendingExit` whose spec permits crossing `slot`.
    fn verify_drain(&mut self, bb: BlockId, slot: LocalId, pending: Option<ValueId>) {
        if !matches!(
            self.body.locals.get(slot).map(|l| l.kind),
            Some(LocalKind::GpuRegistrar { .. })
        ) {
            self.err(
                VerifyErrorKind::DrainViolation,
                Some(bb),
                format!("DrainGpu target l{} is not a GpuRegistrar", slot.0),
            );
            return;
        }
        if let Some(val) = pending {
            let MirTy::PendingExit(spec_id) = self.body.values[val].ty else {
                self.err(
                    VerifyErrorKind::DrainViolation,
                    Some(bb),
                    format!(
                        "DrainGpu pending operand v{} must be a typed PendingExit, not {:?}",
                        val.0, self.body.values[val].ty
                    ),
                );
                return;
            };
            let Some(spec) = self.body.semantics.pending_specs.get(spec_id) else {
                self.err(
                    VerifyErrorKind::DrainViolation,
                    Some(bb),
                    format!("DrainGpu references missing PendingExitSpec({})", spec_id.0),
                );
                return;
            };
            if !spec.allowed_gpu_slots.contains(&slot) {
                self.err(
                    VerifyErrorKind::DrainViolation,
                    Some(bb),
                    format!(
                        "PendingExit({}) on v{} is not permitted to cross GPU registrar l{}",
                        spec_id.0, val.0, slot.0
                    ),
                );
            }
        }
    }

    fn verify_activations(&mut self, dom: &Dominators) {
        let sem = &self.body.semantics;
        let n_opens = sem.opens.len();
        let mut yielded = BTreeSet::new();
        for y in sem.yields.iter() {
            let open = &sem.opens[y.activation];
            let args = &y.caller_body.arguments;
            if args.first() != Some(&y.address)
                || args.len() != 1 + usize::from(open.needs_site_tag())
                || self.body.values[y.address].ty
                    != MirTy::PlaceRef(self.body.locals[open.binding].ty.clone())
                || args
                    .get(1)
                    .is_some_and(|&tag| {
                        let def = &self.body.values[tag];
                        let super::ValueKind::Inst { block, inst } = def.kind else { return true };
                        def.ty != MirTy::SiteTag(y.activation) || !self.body.blocks[block].instructions.iter().any(|i| {
                            i.id == inst && i.result == Some(tag) && matches!(i.kind, InstKind::Constant(c) if sem.constants[c].value == super::MirConstantValue::Int(y.site_index.into()))
                        })
                    })
            {
                self.err(
                    VerifyErrorKind::ActivationAffinity,
                    None,
                    "invalid yielded address or selector",
                );
            }
            if y.site_index >= open.yield_site_count
                || !yielded.insert((y.activation, y.site_index))
            {
                self.err(
                    VerifyErrorKind::ActivationAffinity,
                    None,
                    "duplicate or invalid yield site",
                );
            }
        }

        // Validate static Resume/Yield plans against their OpenPlans.
        for (open_id, open) in sem.opens.iter_enumerated() {
            let OpenTarget::Call {
                receiver,
                args,
                hit,
                finish,
            } = &open.target
            else {
                continue;
            };
            let Some(f) = self
                .env
                .program()
                .functions
                .get(open.accessor.0)
                .filter(|f| f.accessor.is_some())
            else {
                self.err(
                    VerifyErrorKind::ActivationAffinity,
                    None,
                    "missing accessor signature",
                );
                continue;
            };
            if open.type_args.len() != f.generics.params.len() {
                self.err(
                    VerifyErrorKind::ActivationAffinity,
                    None,
                    "wrong accessor type argument count",
                );
                continue;
            }
            let spec = &sem.pending_specs[open.pending_spec];
            let pending = spec
                .has_representation()
                .then_some(MirTy::PendingExit(open.pending_spec));
            let result = self
                .env
                .resolve_type(&f.call_type().substitute(&open.type_args));
            let result = (!self.env.is_void(&result)).then_some(MirTy::Value(result));
            let params = |edge: &Edge| {
                self.body.blocks[edge.target]
                    .params
                    .iter()
                    .map(|&v| &self.body.values[v].ty)
            };
            let accessor = f.accessor.as_ref().unwrap();
            let binding = self
                .env
                .resolve_type(&accessor.ty.substitute(&open.type_args));
            let mut seen = BTreeSet::from([0]);
            let valid_inputs = f.params.first().is_some_and(|p| {
                self.body.values[*receiver].ty
                    == MirTy::PlaceRef(self.env.resolve_type(&p.ty.substitute(&open.type_args)))
            }) && args.len() + 1 == f.params.len()
                && args.iter().all(|&(index, value)| {
                    seen.insert(index)
                        && f.params.get(index).is_some_and(|p| {
                            self.valid_argument(
                                value,
                                p.intent,
                                &p.ty.substitute(&open.type_args),
                                true,
                            )
                        })
                })
                && open.callable_args.iter().eq(args
                    .iter()
                    .filter(|(i, _)| matches!(f.params[*i].ty, crate::checked::Type::Callable(_))));
            let yielded = MirTy::PlaceRef(binding.clone());
            if open.yield_site_count != 0
                || open.always != accessor.always
                || open.fallible != f.result_header_err.is_some()
                || spec
                    .routes
                    .first()
                    .is_some_and(|r| r.route == super::PendingRoute::Miss)
                    == f.guaranteed_yield()
                || !valid_inputs
                || self.body.locals[open.binding].ty != binding
                || !hit.arguments.is_empty()
                || !finish.arguments.is_empty()
                || !params(hit).eq([&yielded])
                || !params(finish).eq(pending.iter().chain(&result))
                || !matches!(self.body.blocks[finish.target].terminator,Terminator::DispatchPending(d) if sem.dispatches[d].spec == open.pending_spec)
            {
                self.err(
                    VerifyErrorKind::ActivationAffinity,
                    None,
                    format!("invalid generic interface for open#{}", open_id.0),
                );
            }
        }
        for (resume_id, resume) in sem.resumes.iter_enumerated() {
            let Some(open) = sem.opens.get(resume.activation) else {
                self.err(
                    VerifyErrorKind::ActivationAffinity,
                    None,
                    format!(
                        "ResumePlan({}) references missing OpenPlan({})",
                        resume_id.0, resume.activation.0
                    ),
                );
                continue;
            };
            if open.needs_site_tag() {
                match resume.site_tag {
                    Some(tag) if self.body.values[tag].ty == MirTy::SiteTag(resume.activation) => {}
                    _ => self.err(
                        VerifyErrorKind::ActivationAffinity,
                        None,
                        format!(
                            "multi-yield ResumePlan({}) requires SiteTag({})",
                            resume_id.0, resume.activation.0
                        ),
                    ),
                }
            } else if resume.site_tag.is_some() {
                self.err(
                    VerifyErrorKind::ActivationAffinity,
                    None,
                    format!(
                        "single-yield ResumePlan({}) must not carry a continuation site tag",
                        resume_id.0
                    ),
                );
            }
            let expected = sem.pending_specs[open.pending_spec]
                .has_representation()
                .then_some(MirTy::PendingExit(open.pending_spec));
            if resume.pending.map(|v| &self.body.values[v].ty) != expected.as_ref() {
                self.err(
                    VerifyErrorKind::ActivationAffinity,
                    None,
                    "resume pending type mismatch",
                );
            }
            if let OpenTarget::Call { finish, .. } = &open.target {
                if !matches!(&*resume.targets, [t] if t.site_index == 0 && t.edge.target == finish.target && &*t.edge.arguments == resume.pending.as_slice())
                {
                    self.err(
                        VerifyErrorKind::ActivationAffinity,
                        None,
                        "invalid generic resume continuation",
                    );
                }
                continue;
            }
            let mut sites = BTreeSet::new();
            for target in &resume.targets {
                if &*target.edge.arguments != resume.pending.as_slice()
                    || !self.body.blocks[target.edge.target]
                        .params
                        .iter()
                        .map(|&v| &self.body.values[v].ty)
                        .eq(expected.iter())
                {
                    self.err(
                        VerifyErrorKind::ActivationAffinity,
                        None,
                        "resume target pending mismatch",
                    );
                }
                if target.site_index >= open.yield_site_count || !sites.insert(target.site_index) {
                    self.err(
                        VerifyErrorKind::ActivationAffinity,
                        None,
                        format!(
                            "ResumePlan({}) has invalid or duplicate site_index {}",
                            resume_id.0, target.site_index
                        ),
                    );
                }
            }
            if sites.len() != open.yield_site_count as usize {
                self.err(
                    VerifyErrorKind::ActivationAffinity,
                    None,
                    format!(
                        "ResumePlan({}) covers {} of {} yield sites",
                        resume_id.0,
                        sites.len(),
                        open.yield_site_count
                    ),
                );
            }
        }

        // Map PendingExitId -> OpenId for activations that close upon dispatch.
        let mut spec_to_open: BTreeMap<PendingExitId, OpenId> = BTreeMap::new();
        for (open_id, open) in sem.opens.iter_enumerated() {
            spec_to_open.insert(open.pending_spec, open_id);
        }

        // Forward path-consistent activation state verification.
        let init_state = vec![ActivationState::Inactive; n_opens];
        // A shared caller can suspend different inner providers at different
        // yield sites. Keep those paths distinct until their matching resume.
        let mut seen = BTreeSet::new();
        let mut worklist = VecDeque::from([(self.body.entry, init_state)]);
        while let Some((bb, mut state)) = worklist.pop_front() {
            if !dom.is_reachable(bb) || !seen.insert((bb, state.clone())) {
                continue;
            }
            let block = &self.body.blocks[bb];

            for inst in &block.instructions {
                if let InstKind::Effect(ObligationOp::EndProjection {
                    activation,
                    binding,
                }) = inst.kind
                {
                    if let ActivationState::CallerYielded(site) = state[activation.index()]
                        && binding == sem.opens[activation].binding
                    {
                        state[activation.index()] = ActivationState::ProjectionEnded(site);
                    } else {
                        self.err(
                            VerifyErrorKind::ActivationAffinity,
                            Some(bb),
                            "invalid EndProjection",
                        );
                    }
                }
            }
            // Compute outgoing state per terminator kind.
            match &block.terminator {
                Terminator::OpenAccessor(open_id) => {
                    let idx = open_id.index();
                    if state[idx] != ActivationState::Inactive {
                        self.err(
                            VerifyErrorKind::ActivationAffinity,
                            Some(bb),
                            format!(
                                "re-opening already active accessor activation {}",
                                open_id.0
                            ),
                        );
                        continue;
                    }
                    state[idx] = ActivationState::ProviderPreYield;
                    let open = &sem.opens[*open_id];
                    match &open.target {
                        OpenTarget::Inlined(entry) => worklist.push_back((entry.target, state)),
                        OpenTarget::Call { hit, finish, .. } => {
                            if !open.always || open.fallible {
                                worklist.push_back((finish.target, state.clone()));
                            }
                            state[idx] = ActivationState::CallerYielded(0);
                            worklist.push_back((hit.target, state));
                        }
                    }
                }
                Terminator::AccessorYield(yield_id) => {
                    let y = &sem.yields[*yield_id];
                    let idx = y.activation.index();
                    if state[idx] != ActivationState::ProviderPreYield {
                        self.err(
                            VerifyErrorKind::ActivationAffinity,
                            Some(bb),
                            format!(
                                "AccessorYield({}) for activation {} in invalid state {:?}",
                                yield_id.0, y.activation.0, state[idx]
                            ),
                        );
                        continue;
                    }
                    state[idx] = ActivationState::CallerYielded(y.site_index);
                    worklist.push_back((y.caller_body.target, state.clone()));
                }
                Terminator::Resume(resume_id) => {
                    let r = &sem.resumes[*resume_id];
                    let idx = r.activation.index();
                    let ActivationState::ProjectionEnded(site) = state[idx] else {
                        self.err(
                            VerifyErrorKind::ActivationAffinity,
                            Some(bb),
                            format!(
                                "invalid or duplicate Resume({}) for activation {} (state {:?})",
                                resume_id.0, r.activation.0, state[idx]
                            ),
                        );
                        continue;
                    };
                    state[idx] = ActivationState::ProviderResumed;
                    for target in r.targets.iter().filter(|t| t.site_index == site) {
                        worklist.push_back((target.edge.target, state.clone()));
                    }
                }
                Terminator::DispatchPending(dispatch_id) => {
                    let d = &sem.dispatches[*dispatch_id];
                    let mut missed = None;
                    if let Some(&open_id) = spec_to_open.get(&d.spec) {
                        let idx = open_id.index();
                        match state[idx] {
                            ActivationState::ProviderPreYield
                                if sem.opens[open_id].always && !sem.opens[open_id].fallible =>
                            {
                                self.err(
                                    VerifyErrorKind::ActivationAffinity,
                                    Some(bb),
                                    "required accessor closed before yield",
                                )
                            }
                            ActivationState::ProviderPreYield
                            | ActivationState::ProviderResumed => {
                                missed = Some(state[idx] == ActivationState::ProviderPreYield);
                                state[idx] = ActivationState::Inactive;
                            }
                            ActivationState::CallerYielded(_)
                            | ActivationState::ProjectionEnded(_) => {
                                self.err(
                                    VerifyErrorKind::ActivationAffinity,
                                    Some(bb),
                                    format!(
                                        "DispatchPending({}) closes activation {} without required Resume",
                                        dispatch_id.0, open_id.0
                                    ),
                                );
                                continue;
                            }
                            ActivationState::Inactive => {
                                // Allowed for an outer/shared dispatch that happens to reuse
                                // a non-activation spec, but not if it claims to close an inactive activation.
                            }
                        }
                    }
                    for arm in &d.arms {
                        let route =
                            sem.pending_specs[d.spec].routes[arm.route_index as usize].route;
                        if missed.is_some_and(|m| m != (route == super::PendingRoute::Miss)) {
                            continue;
                        }
                        worklist.push_back((arm.edge.target, state.clone()));
                    }
                }
                Terminator::Return(_) | Terminator::Complete { .. } => {
                    for (idx, &st) in state.iter().enumerate() {
                        if st != ActivationState::Inactive {
                            self.err(
                                VerifyErrorKind::ActivationAffinity,
                                Some(bb),
                                format!(
                                    "Return reached while accessor activation {} is still {:?} (missing Resume/completion)",
                                    idx, st
                                ),
                            );
                        }
                    }
                }
                Terminator::Trap(_) | Terminator::Unreachable => {}
                other => {
                    for succ in other.successors(sem) {
                        worklist.push_back((succ, state.clone()));
                    }
                }
            }
        }
    }

    fn verify_structure(&mut self, dom: &Dominators) {
        let tree = match &self.body.structure {
            Structure::Structured(tree) => tree,
            Structure::General => {
                if self.require_structured {
                    self.err(
                        VerifyErrorKind::StructuredRegionViolation,
                        None,
                        "expected Structure::Structured(RegionTree), found Structure::General",
                    );
                }
                return;
            }
        };

        let n_blocks = self.body.blocks.len();
        let sem = &self.body.semantics;
        // Compute lexical dominance for regions across suspensions. A resume
        // switch is not a side entrance from every other yield of the provider.
        // SSA verification and code generation still use the full CFG.
        let lexical = sem.opens.iter().any(|o| o.needs_site_tag()).then(|| {
            Dominators::with_successors(self.body, |bb| {
                let term = &self.body.blocks[bb].terminator;
                match term {
                    Terminator::Resume(id) if sem.resumes[*id].site_tag.is_some() => vec![],
                    Terminator::AccessorYield(id)
                        if sem.opens[sem.yields[*id].activation].needs_site_tag() =>
                    {
                        let y = &sem.yields[*id];
                        let mut edges = vec![y.caller_body.target];
                        edges.extend(
                            sem.resumes
                                .iter()
                                .filter(|r| r.activation == y.activation)
                                .flat_map(|r| r.targets.iter())
                                .filter(|t| t.site_index == y.site_index)
                                .map(|t| t.edge.target),
                        );
                        edges
                    }
                    _ => term.successors(sem),
                }
            })
        });
        let dom = lexical.as_ref().unwrap_or(dom);

        if self.require_structured {
            let kind = VerifyErrorKind::StructuredRegionViolation;
            let mut boundaries = BTreeMap::<BlockId, Vec<BlockId>>::new();
            for (&h, &(next, merge)) in &tree.expanded {
                boundaries.entry(next).or_default().push(h);
                boundaries.entry(merge).or_default().push(h);
            }
            for (&h, r) in &tree.markers {
                let merge = match *r {
                    Region::Selection { merge } => merge,
                    Region::Loop {
                        continuing, merge, ..
                    } => {
                        boundaries.entry(continuing).or_default().push(h);
                        merge
                    }
                };
                boundaries.entry(merge).or_default().push(h);
            }
            for (bb, blk) in self.body.blocks.iter_enumerated() {
                let succ = blk.terminator.successors(sem);
                if matches!(blk.terminator, Terminator::ComptimeBranch(_))
                    && !matches!(tree.markers.get(&bb), Some(Region::Selection { .. }))
                {
                    self.err(
                        kind,
                        Some(bb),
                        "comptime branch requires a selection region",
                    );
                } else if succ.len() > 1
                    && !matches!(
                        blk.terminator,
                        Terminator::OpenAccessor(_)
                            | Terminator::Resume(_)
                            | Terminator::DispatchPending(_)
                    )
                    && !tree.markers.contains_key(&bb)
                {
                    self.err(
                        kind,
                        Some(bb),
                        "multi-successor block lacks a region marker",
                    );
                }
                for h in succ {
                    if dom.dominates(h, bb)
                        && !matches!(tree.markers.get(&h), Some(Region::Loop { .. }))
                    {
                        self.err(
                            kind,
                            Some(bb),
                            format!("undeclared loop back-edge to {h:?}"),
                        );
                    }
                }
            }
            // Every arm owns its interior up to a declared join, enclosing
            // break/continue, suspension, or an out-of-line cleanup transfer.
            for (&header, region) in &tree.markers {
                if !dom.is_reachable(header) {
                    continue;
                }
                let merge = match *region {
                    Region::Selection { merge } | Region::Loop { merge, .. } => merge,
                };
                let mut owned = BTreeMap::new();
                for arm in self.body.blocks[header].terminator.successors(sem) {
                    let mut stack = vec![arm];
                    while let Some(bb) = stack.pop() {
                        if bb == merge
                            || bb == header
                            || boundaries.get(&bb).is_some_and(|hs| {
                                hs.iter().any(|&h| h != header && dom.dominates(h, header))
                            })
                        {
                            continue;
                        }
                        let blk = &self.body.blocks[bb];
                        if bb != arm && tree.cleanup_entries.contains(&bb) {
                            continue;
                        }
                        if let Some(owner) = owned.insert(bb, arm) {
                            if owner != arm {
                                self.err(kind, Some(bb), "sibling arm cross-edge");
                            }
                            continue;
                        }
                        if !dom.dominates(header, bb) || !dom.dominates(arm, bb) {
                            self.err(
                                kind,
                                Some(bb),
                                format!("side entry into region {header:?} arm {arm:?}"),
                            );
                            continue;
                        }
                        if !matches!(
                            blk.terminator,
                            Terminator::AccessorYield(_)
                                | Terminator::Resume(_)
                                | Terminator::DispatchPending(_)
                        ) {
                            stack.extend(blk.terminator.successors(sem));
                        }
                    }
                }
            }
        }
        for (&header, region) in &tree.markers {
            if header.index() >= n_blocks {
                self.err(
                    VerifyErrorKind::StructuredRegionViolation,
                    None,
                    format!("region header bb{} out of bounds", header.0),
                );
                continue;
            }
            match region {
                Region::Selection { merge } => {
                    if merge.index() >= n_blocks {
                        self.err(
                            VerifyErrorKind::StructuredRegionViolation,
                            Some(header),
                            format!("selection merge bb{} out of bounds", merge.0),
                        );
                        continue;
                    }
                    if dom.is_reachable(header) && dom.is_reachable(*merge) && !dom.dominates(header, *merge) && !tree.markers.iter().any(|(&outer,r)| outer!=header && dom.dominates(outer,header) && matches!(r,Region::Selection{merge:m}|Region::Loop{merge:m,..} if m==merge)) {
                            self.err(
                                VerifyErrorKind::StructuredRegionViolation,
                                Some(header),
                                format!(
                                    "selection header bb{} does not dominate merge bb{}",
                                    header.0, merge.0
                                ),
                            );
                    }
                }
                Region::Loop {
                    continuing, merge, ..
                } => {
                    if continuing.index() >= n_blocks || merge.index() >= n_blocks {
                        self.err(
                            VerifyErrorKind::StructuredRegionViolation,
                            Some(header),
                            format!(
                                "loop region blocks (continuing bb{}, merge bb{}) out of bounds",
                                continuing.0, merge.0
                            ),
                        );
                        continue;
                    }
                    if dom.is_reachable(header) {
                        if dom.is_reachable(*continuing) && !dom.dominates(header, *continuing) {
                            self.err(
                                VerifyErrorKind::StructuredRegionViolation,
                                Some(header),
                                format!(
                                    "loop header bb{} does not dominate continuing bb{}",
                                    header.0, continuing.0
                                ),
                            );
                        }
                        if dom.is_reachable(*merge) && !dom.dominates(header, *merge) {
                            self.err(
                                VerifyErrorKind::StructuredRegionViolation,
                                Some(header),
                                format!(
                                    "loop header bb{} does not dominate merge bb{}",
                                    header.0, merge.0
                                ),
                            );
                        }
                        // Every back-edge targeting header must originate from the continuing
                        // construct (dominated by `continuing`) or the header itself.
                        for &pred in dom.predecessors(header) {
                            if dom.dominates(header, pred)
                                && !dom.dominates(*continuing, pred)
                                && (pred != header || *continuing != header)
                            {
                                self.err(
                                    VerifyErrorKind::StructuredRegionViolation,
                                    Some(pred),
                                    format!(
                                        "loop back-edge bb{} -> bb{} bypasses continuing construct bb{}",
                                        pred.0, header.0, continuing.0
                                    ),
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Derived CFG reachability, predecessor lists, and Cooper-Harvey-Kennedy dominators.
pub struct Dominators {
    rpo: Vec<BlockId>,
    preds: Vec<Vec<BlockId>>,
    rpo_index: Vec<Option<usize>>,
    idom: Vec<Option<BlockId>>,
}

impl Dominators {
    pub fn compute<Ty: Clone, P: Phase>(body: &Body<Ty, P>) -> Self {
        Self::with_successors(body, |bb| {
            body.blocks[bb].terminator.successors(&body.semantics)
        })
    }
    fn with_successors<Ty: Clone, P: Phase>(
        body: &Body<Ty, P>,
        successors: impl Fn(BlockId) -> Vec<BlockId>,
    ) -> Self {
        let n = body.blocks.len();
        let mut preds = vec![Vec::new(); n];
        let mut postorder = Vec::new();
        let mut visited = vec![false; n];

        // A long shared cleanup chain must not consume the verifier's call stack.
        let mut stack = vec![(body.entry, false)];
        while let Some((bb, done)) = stack.pop() {
            if done {
                postorder.push(bb);
                continue;
            }
            if std::mem::replace(&mut visited[bb.index()], true) {
                continue;
            }
            stack.push((bb, true));
            stack.extend(successors(bb).into_iter().rev().map(|succ| (succ, false)));
        }
        postorder.reverse();
        let rpo = postorder;

        let mut rpo_index = vec![None; n];
        for (idx, &bb) in rpo.iter().enumerate() {
            rpo_index[bb.index()] = Some(idx);
        }

        for &bb in &rpo {
            for succ in successors(bb) {
                preds[succ.index()].push(bb);
            }
        }

        let mut idom = vec![None; n];
        idom[body.entry.index()] = Some(body.entry);

        let intersect = |mut b1: BlockId, mut b2: BlockId, idom: &[Option<BlockId>]| -> BlockId {
            while b1 != b2 {
                while rpo_index[b1.index()].unwrap() > rpo_index[b2.index()].unwrap() {
                    b1 = idom[b1.index()].unwrap();
                }
                while rpo_index[b2.index()].unwrap() > rpo_index[b1.index()].unwrap() {
                    b2 = idom[b2.index()].unwrap();
                }
            }
            b1
        };

        let mut changed = true;
        while changed {
            changed = false;
            for &bb in rpo.iter().skip(1) {
                let mut new_idom = None;
                for &p in &preds[bb.index()] {
                    if idom[p.index()].is_some() {
                        new_idom = Some(match new_idom {
                            None => p,
                            Some(cur) => intersect(p, cur, &idom),
                        });
                    }
                }
                if idom[bb.index()] != new_idom {
                    idom[bb.index()] = new_idom;
                    changed = true;
                }
            }
        }

        Self {
            rpo,
            preds,
            rpo_index,
            idom,
        }
    }

    pub fn reverse_postorder(&self) -> &[BlockId] {
        &self.rpo
    }

    pub fn is_reachable(&self, bb: BlockId) -> bool {
        self.rpo_index.get(bb.index()).is_some_and(Option::is_some)
    }

    pub fn predecessors(&self, bb: BlockId) -> &[BlockId] {
        &self.preds[bb.index()]
    }

    pub fn dominates(&self, a: BlockId, mut b: BlockId) -> bool {
        if !self.is_reachable(a) || !self.is_reachable(b) {
            return false;
        }
        let a_rpo = self.rpo_index[a.index()].unwrap();
        while b != a {
            let b_rpo = self.rpo_index[b.index()].unwrap();
            if b_rpo < a_rpo {
                return false;
            }
            match self.idom[b.index()] {
                Some(parent) if parent != b => b = parent,
                _ => return false,
            }
        }
        true
    }
}

fn place_uses<Ty, P: Phase>(body: &Body<Ty, P>, place_id: super::PlaceId, out: &mut Vec<ValueId>) {
    if let Some(place) = body.places.get(place_id) {
        for proj in &place.projections {
            if let super::PlaceProjection::Index { index, .. } = proj {
                out.push(*index);
            }
        }
    }
}

pub(crate) fn inst_uses<Ty, P: Phase>(body: &Body<Ty, P>, kind: &InstKind) -> Vec<ValueId> {
    let mut out = Vec::new();
    match kind {
        InstKind::Constant(_) | InstKind::Device(_) => {}
        InstKind::Unary(_, v)
        | InstKind::PresentAddress { address: v, .. }
        | InstKind::Project { base: v, .. }
        | InstKind::JoinTask(v)
        | InstKind::PrepareCrossing { pending: v, .. }
        | InstKind::ForwardPending { pending: v, .. }
        | InstKind::ExtractPendingPayload { pending: v, .. }
        | InstKind::IsVariant { value: v, .. }
        | InstKind::VariantField { value: v, .. } => out.push(*v),
        InstKind::Binary(_, l, r) => {
            out.push(*l);
            out.push(*r);
        }
        InstKind::Aggregate(_, elems) => out.extend_from_slice(elems),
        InstKind::Acquire(id) => {
            if let Some(plan) = body.semantics.accesses.get(*id) {
                place_uses(body, plan.place, &mut out);
            }
        }
        InstKind::AddressOf(place) | InstKind::MakeSpan { place, .. } => {
            place_uses(body, *place, &mut out);
        }
        InstKind::Store(id) => {
            if let Some(plan) = body.semantics.stores.get(*id) {
                match plan.target {
                    super::StoreTarget::Place(place) => place_uses(body, place, &mut out),
                    super::StoreTarget::Address(v) => out.push(v),
                }
                out.push(plan.value);
            }
        }
        InstKind::LoadIndex { base, index, .. } => {
            place_uses(body, *base, &mut out);
            out.push(*index);
        }
        InstKind::StoreIndex {
            base, index, value, ..
        } => {
            out.extend([*base, *index, *value]);
        }
        InstKind::MakeEnvironment(id) => {
            if let Some(plan) = body.semantics.environments.get(*id) {
                for cap in &plan.captures {
                    out.push(cap.value);
                }
            }
        }
        InstKind::Call(id) => {
            if let Some(plan) = body.semantics.calls.get(*id) {
                if let super::MirCallTarget::Callable { callee, .. } = &plan.target {
                    out.push(*callee);
                }
                for arg in &plan.args {
                    out.push(arg.value);
                }
            }
        }
        InstKind::Spawn {
            registrar,
            task_env,
            ..
        } => {
            out.push(*registrar);
            out.push(*task_env);
        }
        InstKind::BeginExit { payload, .. } => {
            if let Some(v) = payload {
                out.push(*v);
            }
        }
        InstKind::Effect(op) => match op {
            ObligationOp::EnterScope {
                deadline: Some(v), ..
            }
            | ObligationOp::EnterCancelContext { deadline: v, .. }
            | ObligationOp::DropValue { value: v }
            | ObligationOp::ReportError { value: v } => out.push(*v),
            ObligationOp::DrainGpu {
                pending: Some(v), ..
            } => out.push(*v),
            ObligationOp::LiveUses(values) => out.extend_from_slice(values),
            ObligationOp::BindAlias { source, .. }
            | ObligationOp::EndStep {
                receiver: source, ..
            } => out.push(*source),
            ObligationOp::BindProjection {
                receiver,
                collection,
                ..
            } => {
                out.push(*receiver);
                if let Some((p, _)) = collection {
                    place_uses(body, *p, &mut out);
                }
            }
            ObligationOp::ProtectPlace { place, .. } => place_uses(body, *place, &mut out),
            _ => {}
        },
    }
    out
}

pub(crate) fn term_uses<Ty, P: Phase>(body: &Body<Ty, P>, term: &Terminator) -> Vec<ValueId> {
    let mut out = Vec::new();
    match term {
        Terminator::Branch { condition, .. } => out.push(*condition),
        Terminator::SwitchVariant { value, .. } => out.push(*value),
        Terminator::Checked { operation, .. } => {
            if let Some(op) = body.semantics.checked_ops.get(*operation) {
                out.extend_from_slice(&op.operands);
            }
        }
        Terminator::AccessorYield(id) => {
            if let Some(y) = body.semantics.yields.get(*id) {
                out.push(y.address);
            }
        }
        Terminator::Resume(id) => {
            if let Some(r) = body.semantics.resumes.get(*id) {
                if let Some(tag) = r.site_tag {
                    out.push(tag);
                }
                if let Some(p) = r.pending {
                    out.push(p);
                }
            }
        }
        Terminator::DispatchPending(id) => {
            if let Some(d) = body.semantics.dispatches.get(*id)
                && let Some(p) = d.pending
            {
                out.push(p);
            }
        }
        Terminator::OpenAccessor(id) => {
            if let OpenTarget::Call { receiver, args, .. } = &body.semantics.opens[*id].target {
                out.push(*receiver);
                out.extend(args.iter().map(|a| a.1));
            }
        }
        Terminator::Yield { address, .. } => out.push(*address),
        Terminator::Complete { pending, result } => {
            out.push(*pending);
            out.extend(result);
        }
        Terminator::Return(Some(v)) => out.push(*v),
        _ => {}
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checked::{CheckedProgram, Exit, FnId, Type};
    use crate::mir::{
        Block, BodyOwner, ConcreteTypeEnv, DispatchArm, DispatchPlan, ExitSite, Inst, Local,
        LoopBound, MirConstant, MirConstantValue, OpenPlan, OriginId, PendingExitSpec,
        PendingRoute, PendingRouteSpec, RegionTree, ResumePlan, ResumeTarget, Specialized,
        ValueDef, YieldPlan,
    };

    fn empty_program() -> CheckedProgram {
        CheckedProgram::default()
    }

    fn base_body(ret: Type) -> Body<Type, Specialized> {
        let mut body = Body::new(
            BodyOwner::Function {
                id: FnId(0),
                name: "test".into(),
            },
            ret,
            0,
        );
        body.source.push(crate::diag::Span {
            file: crate::diag::FileId(0),
            start: 0,
            end: 0,
        });
        body
    }

    fn push_const(
        body: &mut Body<Type, Specialized>,
        bb: BlockId,
        value: MirConstantValue,
        ty: Type,
    ) -> ValueId {
        let cid = body.semantics.constants.push(MirConstant {
            value,
            ty: ty.clone(),
        });
        let inst_id = body.next_inst_id();
        let val = body.values.push(ValueDef {
            ty: MirTy::Value(ty),
            kind: ValueKind::Inst {
                block: bb,
                inst: inst_id,
            },
            origin: OriginId(0),
        });
        body.blocks[bb].instructions.push(Inst {
            id: inst_id,
            result: Some(val),
            kind: InstKind::Constant(cid),
            origin: OriginId(0),
        });
        val
    }

    #[test]
    fn rejects_non_dominating_ssa_use() {
        let prog = empty_program();
        let env = ConcreteTypeEnv::new(&prog);
        let mut body = base_body(Type::Int);
        let bb0 = body.blocks.push(Block {
            params: vec![],
            instructions: vec![],
            terminator: Terminator::Unreachable,
        });
        let bb1 = body.blocks.push(Block {
            params: vec![],
            instructions: vec![],
            terminator: Terminator::Unreachable,
        });
        let bb2 = body.blocks.push(Block {
            params: vec![],
            instructions: vec![],
            terminator: Terminator::Unreachable,
        });
        let cond = push_const(&mut body, bb0, MirConstantValue::Bool(true), Type::Bool);
        let v_only_in_bb1 = push_const(&mut body, bb1, MirConstantValue::Int(42), Type::Int);
        body.blocks[bb0].terminator = Terminator::Branch {
            condition: cond,
            yes: Edge::goto(bb1),
            no: Edge::goto(bb2),
        };
        body.blocks[bb1].terminator = Terminator::Goto(Edge::goto(bb2));
        // Invalid: bb2 uses v_only_in_bb1 even though bb0 -> bb2 bypasses bb1.
        body.blocks[bb2].terminator = Terminator::Return(Some(v_only_in_bb1));

        let errs = body.verify(&VerifyContext::new(&env)).unwrap_err();
        assert!(
            errs.iter().any(|e| e.kind == VerifyErrorKind::SsaViolation),
            "expected SSA dominance violation, got {errs:?}"
        );
    }

    #[test]
    fn rejects_arbitrary_i32_or_disallowed_pending_at_gpu_drain() {
        let prog = empty_program();
        let env = ConcreteTypeEnv::new(&prog);
        let mut body = base_body(Type::Void);
        let gpu_slot = body.locals.push(Local {
            name: "gpu".into(),
            ty: Type::Void,
            kind: LocalKind::GpuRegistrar { scope_id: 0 },
            checked_local: None,
            mutable: false,
            borrowed: false,
            origin: OriginId(0),
        });
        let bb0 = body.blocks.push(Block {
            params: vec![],
            instructions: vec![],
            terminator: Terminator::Return(None),
        });
        let raw_i32 = push_const(&mut body, bb0, MirConstantValue::Int(1), Type::I32);
        let inst_id = body.next_inst_id();
        body.blocks[bb0].instructions.push(Inst {
            id: inst_id,
            result: None,
            kind: InstKind::Effect(ObligationOp::DrainGpu {
                slot: gpu_slot,
                pending: Some(raw_i32),
            }),
            origin: OriginId(0),
        });
        let errs = body.verify(&VerifyContext::new(&env)).unwrap_err();
        assert!(
            errs.iter()
                .any(|e| e.kind == VerifyErrorKind::DrainViolation),
            "expected DrainViolation for raw i32 reason, got {errs:?}"
        );

        // Now pass a typed PendingExit whose spec does NOT permit crossing gpu_slot.
        body.blocks[bb0].instructions.pop();
        let spec = body.semantics.pending_specs.push(PendingExitSpec {
            routes: Box::new([PendingRouteSpec {
                route: PendingRoute::Exit(Exit::Fail),
                payload_ty: None,
            }]),
            allowed_gpu_slots: BTreeSet::new(), // gpu_slot missing!
        });
        let site = body.semantics.exit_sites.push(ExitSite {
            exit: Exit::Fail,
            origin: OriginId(0),
        });
        let begin_id = body.next_inst_id();
        let pending_val = body.values.push(ValueDef {
            ty: MirTy::PendingExit(spec),
            kind: ValueKind::Inst {
                block: bb0,
                inst: begin_id,
            },
            origin: OriginId(0),
        });
        body.blocks[bb0].instructions.push(Inst {
            id: begin_id,
            result: Some(pending_val),
            kind: InstKind::BeginExit {
                site,
                spec,
                route_index: 0,
                payload: None,
            },
            origin: OriginId(0),
        });
        let drain_id = body.next_inst_id();
        body.blocks[bb0].instructions.push(Inst {
            id: drain_id,
            result: None,
            kind: InstKind::Effect(ObligationOp::DrainGpu {
                slot: gpu_slot,
                pending: Some(pending_val),
            }),
            origin: OriginId(0),
        });
        let errs = body.verify(&VerifyContext::new(&env)).unwrap_err();
        assert!(
            errs.iter()
                .any(|e| e.kind == VerifyErrorKind::DrainViolation),
            "expected DrainViolation for disallowed registrar crossing, got {errs:?}"
        );

        // Authorization alone is insufficient: initialization must dominate the drain.
        body.semantics.pending_specs[spec]
            .allowed_gpu_slots
            .insert(gpu_slot);
        assert!(body.verify(&VerifyContext::new(&env)).is_err());
        let id = body.next_inst_id();
        body.blocks[bb0].instructions.insert(
            0,
            Inst {
                id,
                result: None,
                kind: InstKind::Effect(ObligationOp::InitGpuScope { slot: gpu_slot }),
                origin: OriginId(0),
            },
        );
        body.verify(&VerifyContext::new(&env))
            .expect("valid dominating PendingExit drain must verify");
    }

    #[test]
    fn rejects_missing_and_duplicate_accessor_resume() {
        let prog = empty_program();
        let env = ConcreteTypeEnv::new(&prog);
        let mut body = base_body(Type::Void);
        let binding = body.locals.push(Local {
            name: "n".into(),
            ty: Type::Int,
            kind: LocalKind::ProjectionBinding {
                activation: OpenId(0),
            },
            checked_local: None,
            mutable: true,
            borrowed: true,
            origin: OriginId(0),
        });
        let spec = body.semantics.pending_specs.push(PendingExitSpec {
            routes: Box::new([PendingRouteSpec {
                route: PendingRoute::Normal,
                payload_ty: None,
            }]),
            allowed_gpu_slots: BTreeSet::new(),
        });
        let bb_open = body.blocks.push(Block {
            params: vec![],
            instructions: vec![],
            terminator: Terminator::Unreachable,
        });
        let bb_prov = body.blocks.push(Block {
            params: vec![],
            instructions: vec![],
            terminator: Terminator::Unreachable,
        });
        let bb_caller = body.blocks.push(Block {
            params: vec![],
            instructions: vec![],
            terminator: Terminator::Return(None), // MISSING RESUME!
        });
        let bb_resume = body.blocks.push(Block {
            params: vec![],
            instructions: vec![],
            terminator: Terminator::Unreachable,
        });
        let bb_done = body.blocks.push(Block {
            params: vec![],
            instructions: vec![],
            terminator: Terminator::Return(None),
        });

        let open_id = body.semantics.opens.push(OpenPlan {
            accessor: FnId(1),
            type_args: Box::new([]),
            callable_args: Box::new([]),
            binding,
            always: true,
            fallible: false,
            target: OpenTarget::Inlined(Edge::goto(bb_prov)),
            pending_spec: spec,
            yield_site_count: 1,
        });
        let place = body.places.push(crate::mir::Place {
            root: binding,
            projections: Box::new([]),
            ty: Type::Int,
        });
        let addr_val = inst(
            &mut body,
            bb_prov,
            InstKind::AddressOf(place),
            Some(MirTy::PlaceRef(Type::Int)),
        )
        .unwrap();
        let param = body.values.push(ValueDef {
            ty: MirTy::PlaceRef(Type::Int),
            kind: ValueKind::BlockParam {
                block: bb_caller,
                index: 0,
            },
            origin: OriginId(0),
        });
        body.blocks[bb_caller].params.push(param);
        let yield_id = body.semantics.yields.push(YieldPlan {
            activation: open_id,
            site_index: 0,
            address: addr_val,
            caller_body: Edge::with_args(bb_caller, [addr_val]),
        });
        body.blocks[bb_open].terminator = Terminator::OpenAccessor(open_id);
        body.blocks[bb_prov].terminator = Terminator::AccessorYield(yield_id);

        // 1. Missing resume on Return must be rejected.
        let errs = body.verify(&VerifyContext::new(&env)).unwrap_err();
        assert!(
            errs.iter()
                .any(|e| e.kind == VerifyErrorKind::ActivationAffinity),
            "expected ActivationAffinity for missing resume, got {errs:?}"
        );

        // 2. Duplicate resume (bb_resume resumes the same activation again!) must be rejected.
        let resume_id = body.semantics.resumes.push(ResumePlan {
            activation: open_id,
            site_tag: None,
            pending: None,
            targets: Box::new([ResumeTarget {
                site_index: 0,
                edge: Edge::goto(bb_resume),
            }]),
        });
        body.blocks[bb_caller].terminator = Terminator::Resume(resume_id);
        inst(
            &mut body,
            bb_caller,
            InstKind::Effect(ObligationOp::EndProjection {
                activation: open_id,
                binding,
            }),
            None,
        );
        body.blocks[bb_resume].terminator = Terminator::Resume(resume_id); // DUPLICATE!
        let errs = body.verify(&VerifyContext::new(&env)).unwrap_err();
        assert!(
            errs.iter()
                .any(|e| e.kind == VerifyErrorKind::ActivationAffinity),
            "expected ActivationAffinity for duplicate resume, got {errs:?}"
        );

        // 3. Proper DispatchPending closes the singleton activation cleanly with zero tags.
        let dispatch_id = body.semantics.dispatches.push(DispatchPlan {
            spec,
            pending: None,
            arms: Box::new([DispatchArm {
                route_index: 0,
                edge: Edge::goto(bb_done),
            }]),
        });
        body.blocks[bb_resume].terminator = Terminator::DispatchPending(dispatch_id);
        let mut missing_end = body.clone();
        missing_end.blocks[bb_caller].instructions.clear();
        rejects(
            &missing_end,
            VerifyErrorKind::ActivationAffinity,
            "CallerYielded",
        );
        let mut unrelated = body.clone();
        unrelated.semantics.dispatches[dispatch_id].pending = Some(addr_val);
        rejects(
            &unrelated,
            VerifyErrorKind::PendingExitViolation,
            "empty singleton",
        );
        body.verify(&VerifyContext::new(&env))
            .expect("valid singleton zero-tag accessor activation must verify");
        assert_eq!(body.tagged_continuation_count(), 0);
        body.blocks[bb_prov].terminator = Terminator::DispatchPending(dispatch_id);
        rejects(&body, VerifyErrorKind::ActivationAffinity, "before yield");
        body.blocks[bb_prov].terminator = Terminator::AccessorYield(yield_id);
        body.semantics
            .yields
            .push(body.semantics.yields[yield_id].clone());
        rejects(&body, VerifyErrorKind::ActivationAffinity, "yield site");
    }

    type TestBody = Body<Type, Specialized>;
    fn rejects(b: &TestBody, kind: VerifyErrorKind, needle: &str) {
        let prog = empty_program();
        let env = ConcreteTypeEnv::new(&prog);
        let errors = b.verify(&VerifyContext::structured(&env)).unwrap_err();
        assert!(
            errors
                .iter()
                .any(|e| e.kind == kind && e.message.contains(needle)),
            "expected {kind:?} {needle}, got {errors:?}"
        );
    }
    fn blocks(count: usize) -> TestBody {
        let mut b = base_body(Type::Void);
        for _ in 0..count {
            b.blocks.push(Block {
                params: vec![],
                instructions: vec![],
                terminator: Terminator::Return(None),
            });
        }
        b
    }
    fn local(b: &mut TestBody, kind: LocalKind) -> LocalId {
        b.locals.push(Local {
            name: "test".into(),
            ty: Type::Int,
            kind,
            checked_local: None,
            mutable: false,
            borrowed: false,
            origin: OriginId(0),
        })
    }
    fn inst(
        b: &mut TestBody,
        bb: BlockId,
        kind: InstKind,
        ty: Option<MirTy<Type>>,
    ) -> Option<ValueId> {
        let id = b.next_inst_id();
        let origin = OriginId(0);
        let result = ty.map(|ty| {
            b.values.push(ValueDef {
                ty,
                origin,
                kind: ValueKind::Inst {
                    block: bb,
                    inst: id,
                },
            })
        });
        b.blocks[bb].instructions.push(Inst {
            id,
            kind,
            result,
            origin,
        });
        result
    }
    #[test]
    fn specialized_rejects_analysis_only_effects() {
        let mut b = blocks(1);
        let local = local(&mut b, LocalKind::User);
        inst(
            &mut b,
            BlockId(0),
            InstKind::Effect(ObligationOp::StorageDead { local }),
            None,
        );
        rejects(&b, VerifyErrorKind::TypeMismatch, "analysis-only effect");
    }

    #[test]
    fn generic_accessor_requires_exact_arguments() {
        use crate::{checked, diag::SourceMap, hir, pkg, util::TempDir};
        let dir = TempDir::new(&std::env::temp_dir()).unwrap();
        let path = dir.path().join("main.vro");
        std::fs::write(
            &path,
            r#"
struct Cell[T] { n: T }
impl[T: Copy] Cell[T] {
    accessor always slot(mut self, n: T, yes: bool, f: (T) -> T) -> mut T {
        if yes { self.n = f(n) }
        yield mut self.n
    }
}
fn main() {
    var c = Cell.[int] { n: 0 }
    with mut x = c.slot(1, true, |v| v) { x += 1 }
}
"#,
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
        let program = checked::check_package(&hir, &graph).unwrap();
        let env = crate::mir::GenericTypeEnv::new(&program);
        let ctx = VerifyContext::structured(&env);
        let body = program
            .mir
            .functions
            .values()
            .find(|b| !b.0.semantics.opens.is_empty())
            .unwrap();
        body.verify(&ctx).unwrap();
        for case in [
            "missing",
            "duplicate",
            "mistyped",
            "missing type",
            "extra type",
            "receiver",
            "binding",
            "witness",
        ] {
            let mut bad = body.clone();
            let open = &mut bad.0.semantics.opens[OpenId(0)];
            let OpenTarget::Call { args, receiver, .. } = &mut open.target else {
                unreachable!()
            };
            match case {
                "missing" => *args = Box::new([args[0], args[2]]),
                "duplicate" => args[1] = args[0],
                "mistyped" => args[0].1 = args[1].1,
                "missing type" => open.type_args = Box::new([]),
                "extra type" => open.type_args = Box::new([open.type_args[0].clone(), Type::Bool]),
                "receiver" => *receiver = args[0].1,
                "binding" => bad.0.locals[open.binding].ty = Type::Bool,
                _ => open.callable_args = Box::new([]),
            }
            let errors = bad.verify(&ctx).unwrap_err();
            assert!(
                errors
                    .iter()
                    .any(|e| e.kind == VerifyErrorKind::ActivationAffinity),
                "{case}: {errors:?}"
            );
        }
    }

    fn pending_body() -> (TestBody, PendingExitId, ValueId, LocalId) {
        let mut b = blocks(1);
        let bb = b.entry;
        let slot = local(&mut b, LocalKind::GpuRegistrar { scope_id: 0 });
        inst(
            &mut b,
            bb,
            InstKind::Effect(ObligationOp::InitGpuScope { slot }),
            None,
        );
        let spec = b.semantics.pending_specs.push(PendingExitSpec {
            routes: Box::new([PendingRouteSpec {
                route: PendingRoute::Exit(Exit::Fail),
                payload_ty: None,
            }]),
            allowed_gpu_slots: BTreeSet::from([slot]),
        });
        let site = b.semantics.exit_sites.push(ExitSite {
            exit: Exit::Fail,
            origin: OriginId(0),
        });
        let v = inst(
            &mut b,
            bb,
            InstKind::BeginExit {
                site,
                spec,
                route_index: 0,
                payload: None,
            },
            Some(MirTy::PendingExit(spec)),
        )
        .unwrap();
        (b, spec, v, slot)
    }
    #[test]
    fn rejects_missing_or_stale_drain_receipts() {
        let (mut b, spec, p, slot) = pending_body();
        let bb = b.entry;
        let scope = local(&mut b, LocalKind::ScopeRegistrar);
        let current = inst(
            &mut b,
            bb,
            InstKind::PrepareCrossing { pending: p, scope },
            Some(MirTy::PendingExit(spec)),
        )
        .unwrap();
        for pending in [None, Some(p), Some(current)] {
            let mut case = b.clone();
            inst(
                &mut case,
                bb,
                InstKind::Effect(ObligationOp::DrainGpu { slot, pending }),
                None,
            );
            if pending == Some(current) {
                case.verify(&VerifyContext::new(&ConcreteTypeEnv::new(&empty_program())))
                    .unwrap();
            } else {
                rejects(&case, VerifyErrorKind::DrainViolation, "stale");
            }
        }
    }
    #[test]
    fn rejects_forged_pending_and_mismatched_exit() {
        let (mut b, spec, _, _) = pending_body();
        let bb = b.entry;
        b.semantics.exit_sites[crate::mir::ExitSiteId(0)].exit = Exit::Return;
        rejects(&b, VerifyErrorKind::PendingExitViolation, "exit-site");
        let v = push_const(&mut b, bb, MirConstantValue::Int(0), Type::Int);
        b.values[v].ty = MirTy::PendingExit(spec);
        rejects(&b, VerifyErrorKind::TypeMismatch, "Constant");
        b.semantics.pending_specs[spec].routes = Box::new([]);
        rejects(&b, VerifyErrorKind::PendingExitViolation, "empty pending");
    }
    #[test]
    fn rejects_invalid_forward_maps() {
        let (mut b, spec, pending, _) = pending_body();
        let bb = b.entry;
        let mut other = b.semantics.pending_specs[spec].clone();
        other.routes[0].route = PendingRoute::Exit(Exit::Return);
        let to_spec = b.semantics.pending_specs.push(other);
        for (map, needle) in [
            (vec![], "empty or duplicate"),
            (vec![(0, 0), (0, 0)], "empty or duplicate"),
            (vec![(0, 3)], "out of bounds"),
            (vec![(0, 0)], "identity or payload"),
        ] {
            let mut case = b.clone();
            inst(
                &mut case,
                bb,
                InstKind::ForwardPending {
                    pending,
                    from_spec: spec,
                    to_spec,
                    route_map: map.into_boxed_slice(),
                },
                Some(MirTy::PendingExit(to_spec)),
            );
            rejects(&case, VerifyErrorKind::PendingExitViolation, needle);
        }
    }
    #[test]
    fn rejects_inactive_payload() {
        let (mut b, spec, pending, _) = pending_body();
        let bb = b.entry;
        let mut routes = b.semantics.pending_specs[spec].routes.to_vec();
        routes.push(PendingRouteSpec {
            route: PendingRoute::Exit(Exit::Return),
            payload_ty: Some(MirTy::Value(Type::Int)),
        });
        b.semantics.pending_specs[spec].routes = routes.into_boxed_slice();
        inst(
            &mut b,
            bb,
            InstKind::ExtractPendingPayload {
                pending,
                spec,
                route_index: 1,
            },
            Some(MirTy::Value(Type::Int)),
        );
        rejects(&b, VerifyErrorKind::PendingExitViolation, "inactive route");
    }
    #[test]
    fn rejects_unresolved_device_callback() {
        use crate::checked::{BuiltinOp, gpu::GpuOp};
        use crate::mir::{CallPlan, MirBuiltinOp, MirCallTarget};
        let mut b = blocks(1);
        b.semantics.calls.push(CallPlan {
            args: Box::new([]),
            return_ty: Type::Void,
            target: MirCallTarget::Builtin(MirBuiltinOp::Checked(BuiltinOp::Gpu(GpuOp::Tabulate(
                None,
            )))),
        });
        rejects(&b, VerifyErrorKind::TypeMismatch, "specialized MIR");
    }

    #[test]
    fn rejects_orphan_resume_and_invalid_arena_references() {
        use crate::mir::*;
        let mut b = blocks(1);
        let bb = b.entry;
        let id = b.semantics.resumes.push(ResumePlan {
            activation: OpenId(0),
            site_tag: None,
            pending: None,
            targets: Box::new([]),
        });
        b.blocks[bb].terminator = Terminator::Resume(id);
        rejects(&b, VerifyErrorKind::ActivationAffinity, "out of bounds");
        for kind in [
            InstKind::Store(StoreId(u32::MAX)),
            InstKind::AddressOf(PlaceId(123)),
            InstKind::JoinTask(ValueId(33)),
            InstKind::Effect(ObligationOp::InitGpuScope { slot: LocalId(1) }),
        ] {
            let mut case = blocks(1);
            inst(&mut case, bb, kind, None);
            rejects(&case, VerifyErrorKind::MissingSemanticPlan, "out of bounds");
        }
        let mut b = blocks(1);
        b.semantics.stores.push(StorePlan {
            target: StoreTarget::Place(PlaceId(0)),
            value: ValueId(12),
            op: None,
            partial_init: false,
        });
        rejects(&b, VerifyErrorKind::MissingSemanticPlan, "out of bounds");
    }
    #[test]
    fn rejects_non_dominating_indirect_operands() {
        use crate::mir::*;
        let mut b = blocks(4);
        let [entry, left, right, end] = [0, 1, 2, 3].map(BlockId);
        let cond = push_const(&mut b, entry, MirConstantValue::Bool(true), Type::Bool);
        b.blocks[entry].terminator = Terminator::Branch {
            condition: cond,
            yes: Edge::goto(left),
            no: Edge::goto(right),
        };
        let foreign = push_const(&mut b, left, MirConstantValue::Int(1), Type::Int);
        let slot = local(&mut b, LocalKind::GpuRegistrar { scope_id: 0 });
        let place = b.places.push(Place {
            root: slot,
            projections: Box::new([PlaceProjection::Index {
                index: foreign,
                proven_in_bounds: false,
            }]),
            ty: Type::Int,
        });
        let call = b.semantics.calls.push(CallPlan {
            target: MirCallTarget::Callable {
                callee: foreign,
                direct: None,
            },
            args: Box::new([]),
            return_ty: Type::Void,
        });
        for kind in [
            InstKind::AddressOf(place),
            InstKind::Call(call),
            InstKind::Effect(ObligationOp::DrainGpu {
                slot,
                pending: Some(foreign),
            }),
        ] {
            let mut case = b.clone();
            inst(&mut case, right, kind, None);
            rejects(&case, VerifyErrorKind::SsaViolation, "does not dominate");
        }
        let param = b.values.push(ValueDef {
            ty: MirTy::Value(Type::Int),
            kind: ValueKind::BlockParam {
                block: end,
                index: 0,
            },
            origin: OriginId(0),
        });
        b.blocks[end].params.push(param);
        let spec = b.semantics.pending_specs.push(PendingExitSpec {
            routes: Box::new([PendingRouteSpec {
                route: PendingRoute::Normal,
                payload_ty: None,
            }]),
            allowed_gpu_slots: BTreeSet::new(),
        });
        let activation = b.semantics.opens.push(OpenPlan {
            accessor: FnId(1),
            type_args: Box::new([]),
            callable_args: Box::new([]),
            binding: slot,
            always: true,
            fallible: false,
            target: OpenTarget::Inlined(Edge::goto(left)),
            pending_spec: spec,
            yield_site_count: 1,
        });
        let resume = b.semantics.resumes.push(ResumePlan {
            activation,
            site_tag: None,
            pending: Some(foreign),
            targets: Box::new([]),
        });
        let dispatch = b.semantics.dispatches.push(DispatchPlan {
            spec,
            pending: Some(foreign),
            arms: Box::new([]),
        });
        for term in [
            Terminator::Goto(Edge::with_args(end, [foreign])),
            Terminator::Resume(resume),
            Terminator::DispatchPending(dispatch),
        ] {
            b.blocks[right].terminator = term;
            rejects(&b, VerifyErrorKind::SsaViolation, "does not dominate");
        }
    }
    #[test]
    fn rejects_undeclared_cycle_self_edge_and_cross_arm() {
        let mut b = blocks(4);
        let [h, a, z, m] = [0, 1, 2, 3].map(BlockId);
        b.blocks[h].terminator = Terminator::Goto(Edge::goto(h));
        let kind = VerifyErrorKind::StructuredRegionViolation;
        rejects(&b, kind, "undeclared loop");
        let mut tree = RegionTree::default();
        tree.markers.insert(
            h,
            Region::Loop {
                continuing: a,
                merge: m,
                bound: LoopBound::Unbounded,
            },
        );
        b.structure = Structure::Structured(tree.clone());
        rejects(&b, kind, "bypasses continuing");
        let condition = push_const(&mut b, h, MirConstantValue::Bool(true), Type::Bool);
        b.blocks[h].terminator = Terminator::Branch {
            condition,
            yes: Edge::goto(a),
            no: Edge::goto(z),
        };
        b.blocks[a].terminator = Terminator::Goto(Edge::goto(z));
        b.blocks[z].terminator = Terminator::Goto(Edge::goto(m));
        tree.markers.insert(h, Region::Selection { merge: m });
        b.structure = Structure::Structured(tree);
        rejects(&b, kind, "sibling arm");
    }

    #[test]
    fn rejects_invalid_structured_region_merge_and_loop_back_edge() {
        let prog = empty_program();
        let env = ConcreteTypeEnv::new(&prog);
        let mut body = base_body(Type::Void);
        let bb0 = body.blocks.push(Block {
            params: vec![],
            instructions: vec![],
            terminator: Terminator::Unreachable,
        });
        let bb1 = body.blocks.push(Block {
            params: vec![],
            instructions: vec![],
            terminator: Terminator::Unreachable,
        });
        let bb2 = body.blocks.push(Block {
            params: vec![],
            instructions: vec![],
            terminator: Terminator::Unreachable,
        });
        let bb_merge = body.blocks.push(Block {
            params: vec![],
            instructions: vec![],
            terminator: Terminator::Return(None),
        });
        let cond = push_const(&mut body, bb0, MirConstantValue::Bool(true), Type::Bool);
        // Loop header is bb1, continuing is bb2, but bb1's body (bb_rogue) jumps
        // straight back to bb1 bypassing continuing bb2!
        let bb_rogue = body.blocks.push(Block {
            params: vec![],
            instructions: vec![],
            terminator: Terminator::Goto(Edge::goto(bb1)), // rogue back-edge bypassing continuing!
        });
        body.blocks[bb0].terminator = Terminator::Goto(Edge::goto(bb1));
        body.blocks[bb1].terminator = Terminator::Branch {
            condition: cond,
            yes: Edge::goto(bb_rogue),
            no: Edge::goto(bb_merge),
        };
        body.blocks[bb2].terminator = Terminator::Goto(Edge::goto(bb1));
        let mut tree = RegionTree::default();
        tree.markers.insert(
            bb1,
            Region::Loop {
                continuing: bb2,
                merge: bb_merge,
                bound: LoopBound::Unbounded,
            },
        );
        body.structure = Structure::Structured(tree);

        let errs = body.verify(&VerifyContext::structured(&env)).unwrap_err();
        assert!(
            errs.iter()
                .any(|e| e.kind == VerifyErrorKind::StructuredRegionViolation),
            "expected StructuredRegionViolation for rogue back-edge, got {errs:?}"
        );
    }
}
