//! Inputs to downstream checking that aren't fully described by the public API.
//! File IDs select declarations; neither IDs nor diagnostic sites identify them.
use super::{BTreeMap, PathBuf, digest};
use crate::checked::{inspect, *};
use crate::diag::Span;
use crate::mir::{self, GenericTypeEnv};

pub(crate) fn instance_type(p: &CheckedProgram, t: &Type) -> String {
    Facts(p).ty(t, &GenericParams::default())
}

// Static methods have no receiver in their signature. Identify the declaring
// type and trait by declaration, independently of the spelling used by inspect.
pub(crate) fn function_owner_key(p: &CheckedProgram, id: FnId) -> String {
    let facts = Facts(p);
    let ty = |t: &Type| facts.ty(t, &p.functions[id.0].generics);
    match p.function_owner(id) {
        FunctionOwner::Free => "free".into(),
        FunctionOwner::Inherent(t) => digest(&("inherent", ty(t))),
        FunctionOwner::Default(tr) => digest(&("default", facts.declaration(tr.span, &tr.name))),
        FunctionOwner::Implementation(imp) => {
            let tr = &p.traits[imp.trait_ref.trait_id.0];
            digest(&(
                "impl",
                facts.declaration(tr.span, &tr.name),
                imp.trait_ref.args.iter().map(ty).collect::<Vec<_>>(),
                ty(&imp.target_ty),
            ))
        }
    }
}

pub(crate) fn signature_key(p: &CheckedProgram, id: FnId) -> String {
    let facts = Facts(p);
    let f = &p.functions[id.0];
    let env = &f.generics;
    let ty = |t: &Type| facts.ty(t, env);
    let bounds = |refs: &[TraitRef]| {
        refs.iter()
            .map(|r| facts.trait_ref(r, env))
            .collect::<Vec<_>>()
    };
    let generics = env
        .params
        .iter()
        .map(|param| {
            (
                param.implicit,
                bounds(&param.bounds),
                param.const_ty.as_ref().map(ty),
                param.default.as_ref().map(ty),
                param
                    .callable
                    .as_ref()
                    .map(|(_, sig)| facts.callable(sig, env)),
            )
        })
        .collect::<Vec<_>>();
    let predicates = env
        .predicates
        .iter()
        .map(|(t, refs)| (ty(t), bounds(refs)))
        .collect::<Vec<_>>();
    let params = f
        .params
        .iter()
        .map(|a| (a.intent, ty(&a.ty), facts.sources(&a.writeback_from)))
        .collect::<Vec<_>>();
    digest(&(
        function_owner_key(p, id),
        (
            p.portable_functions.contains(&id),
            p.gpu.kernels.contains_key(&id),
            p.gpu.additions(id).f64,
        ),
        generics,
        predicates,
        params,
        facts.ty(&f.call_type(), env),
        facts.lending(&f.lending),
        facts.sources(&f.from_sources),
        format!("{:?}", f.boundary),
    ))
}

struct Facts<'a>(&'a CheckedProgram);

impl Facts<'_> {
    fn needs_body(&self, id: FnId, f: &CheckedFunction) -> bool {
        let p = self.0;
        p.gpu.kernels.contains_key(&id)
            || p.gpu.device_functions.contains(&id)
            || p.portable_functions.contains(&id)
            || p.portable_obligations.contains(&id)
            || p.const_functions.contains(&id)
            || p.action_obligations.contains(&id)
            || !f.generics.params.is_empty()
            || (f.accessor.is_some() && (f.is_pub || f.impl_trait.is_some()))
    }

    fn referenced_fns(&self, id: FnId, out: &mut Vec<FnId>) {
        let p = self.0;
        if let Some(defaults) = p.parameter_defaults.get(&id) {
            for value in defaults {
                if let Some(ParameterDefault::Callback(shape)) = value {
                    out.push(shape.function);
                }
            }
        }
        let Some(body) = p.mir.functions.get(&id) else {
            return;
        };
        let b = &body.0;
        for c in b.semantics.constants.iter() {
            if let mir::MirConstantValue::FunctionAddress { id, .. } = c.value {
                out.push(id);
            }
        }
        for env in b.semantics.environments.iter() {
            if let Type::Closure(shape) = &env.env_ty {
                out.push(shape.function);
            }
        }
        for inst in b.blocks.iter().flat_map(|blk| &blk.instructions) {
            if let mir::InstKind::Spawn { direct, .. } = inst.kind {
                out.push(direct);
            }
        }
        for open in b.semantics.opens.iter() {
            out.push(open.accessor);
        }
        for call in b.semantics.calls.iter() {
            match &call.target {
                mir::MirCallTarget::Function { id, .. } => out.push(*id),
                mir::MirCallTarget::Callable {
                    direct: Some(id), ..
                } => out.push(*id),
                mir::MirCallTarget::Builtin(op) => op.visit_callees(|callee| out.push(callee)),
                _ => (),
            }
        }
    }

    fn declaration(&self, span: Span, name: &str) -> String {
        let module = self.0.modules.iter().find(|m| m.files.contains(&span.file));
        digest(&(module.map(|m| &m.stable_path), name))
    }

    fn trait_ref(&self, reference: &TraitRef, env: &GenericParams) -> String {
        let tr = &self.0.traits[reference.trait_id.0];
        let args = reference
            .args
            .iter()
            .map(|t| self.ty(t, env))
            .collect::<Vec<_>>();
        digest(&(self.declaration(tr.span, &tr.name), args))
    }

    fn operation(&self, op: &LendingOperation) -> String {
        match op {
            LendingOperation::Invocation => "invocation".into(),
            LendingOperation::Function(id) => {
                let f = &self.0.functions[id.0];
                digest(&(
                    self.declaration(f.span, &f.name),
                    function_owner_key(self.0, *id),
                ))
            }
            LendingOperation::Method(tr, slot) => {
                let t = &self.0.traits[tr.trait_id.0];
                digest(&(
                    self.trait_ref(tr, &GenericParams::default()),
                    &t.methods[*slot].name,
                ))
            }
        }
    }

    fn path(&self, path: &[LoanProjection]) -> Vec<String> {
        path.iter()
            .map(|part| match part {
                LoanProjection::Region(RegionId(id, index)) => {
                    let s = &self.0.structs[id.0];
                    format!("region:{}:{index}", self.declaration(s.span, &s.name))
                }
                LoanProjection::Variant(VariantId::Enum(id, index)) => {
                    let e = &self.0.enums[id.0];
                    format!("variant:{}:{index}", self.declaration(e.span, &e.name))
                }
                LoanProjection::Split { right, .. } => format!("split:{right}"),
                LoanProjection::SpanWindow { start, len, .. } => {
                    format!("window:{start:?}:{len:?}")
                }
                _ => format!("{part:?}"),
            })
            .collect()
    }

    fn sources(&self, sources: &[DependencySource]) -> Vec<String> {
        sources
            .iter()
            .map(|s| {
                let inputs = s
                    .bindings
                    .iter()
                    .map(|i| (&i.name, i.param_index, self.sources(&i.terms)))
                    .collect::<Vec<_>>();
                digest(&(
                    s.resolved.as_ref().map(|op| self.operation(op)),
                    &s.operation,
                    inputs,
                    self.path(&s.component),
                    s.param,
                    s.kind as u8,
                    self.path(&s.selector),
                ))
            })
            .collect()
    }

    fn lending(&self, contract: &LendingContract) -> String {
        digest(
            &contract
                .0
                .iter()
                .map(|(slot, bounds)| {
                    (
                        slot,
                        bounds
                            .iter()
                            .map(|b| {
                                (
                                    b.operation.as_ref().map(|op| self.operation(op)),
                                    &b.path,
                                    b.growth,
                                    self.sources(&b.sources),
                                )
                            })
                            .collect::<Vec<_>>(),
                    )
                })
                .collect::<Vec<_>>(),
        )
    }

    fn callable(&self, sig: &CallableSignature, env: &GenericParams) -> String {
        let effects = &sig.effects;
        let params = sig
            .params
            .iter()
            .map(|(intent, t)| (intent, self.ty(t, env)))
            .collect::<Vec<_>>();
        let writes = effects
            .writes
            .iter()
            .map(|(slot, terms)| (slot, self.sources(terms)))
            .collect::<Vec<_>>();
        digest(&(
            format!("{:?}", sig.abi),
            format!("{:?}", sig.mode),
            sig.owned,
            sig.send,
            sig.share,
            params,
            self.ty(&sig.result, env),
            effects.pure,
            self.lending(&effects.lending),
            self.sources(&effects.from),
            writes,
        ))
    }

    // In particular, an opaque result can switch between identically named
    // private types without changing its rendered public bounds.
    fn ty(&self, t: &Type, env: &GenericParams) -> String {
        let args = |types: &[Type]| types.iter().map(|t| self.ty(t, env)).collect::<Vec<_>>();
        t.display_with_generics(
            self.0,
            env,
            false,
            &|t| match t {
                Type::Param(index) => Some(digest(&("param", index))),
                Type::AssocProj {
                    base,
                    trait_ref,
                    assoc,
                } => Some(digest(&(
                    "assoc",
                    self.ty(base, env),
                    self.trait_ref(trait_ref, env),
                    assoc,
                ))),
                Type::Callable(sig) | Type::FnPointer(sig) => Some(digest(&(
                    matches!(t, Type::FnPointer(_)),
                    self.callable(sig, env),
                ))),
                Type::Struct(id, a) => {
                    let s = &self.0.structs[id.0];
                    Some(digest(&(
                        "struct",
                        self.declaration(s.span, &s.name),
                        args(a),
                    )))
                }
                Type::Enum(id, a) => {
                    let e = &self.0.enums[id.0];
                    Some(digest(&(
                        "enum",
                        self.declaration(e.span, &e.name),
                        args(a),
                    )))
                }
                Type::Closure(shape) => {
                    let fields = shape
                        .fields
                        .iter()
                        .map(|(mode, t)| (format!("{mode:?}"), self.ty(t, env)))
                        .collect::<Vec<_>>();
                    Some(digest(&(
                        "closure",
                        &self.0.mir.functions[&shape.function].0.stable_key,
                        shape.named_captures,
                        args(&shape.type_args),
                        fields,
                        self.callable(&shape.signature, env),
                    )))
                }
                Type::Const(e) => Some(self.expression(e, env)),
                _ => None,
            },
            &|id| {
                let tr = &self.0.traits[id.0];
                self.declaration(tr.span, &tr.name)
            },
        )
    }

    fn expression(&self, e: &ConstExpr, env: &GenericParams) -> String {
        use ConstExprKind::*;
        let expr = |e| self.expression(e, env);
        let value = match &e.kind {
            Unary(op, child) => digest(&(format!("{op:?}"), expr(child))),
            Binary(op, lhs, rhs) => digest(&(format!("{op:?}"), expr(lhs), expr(rhs))),
            Convert(child) => digest(&("convert", expr(child))),
            Exact(child) => digest(&("exact", expr(child))),
            If(cond, yes, no) => digest(&("if", expr(cond), expr(yes), expr(no))),
            Call(id, args, operands) => digest(&(
                self.operation(&LendingOperation::Function(*id)),
                args.iter().map(|t| self.ty(t, env)).collect::<Vec<_>>(),
                operands
                    .iter()
                    .map(|(index, e)| (index, expr(e)))
                    .collect::<Vec<_>>(),
            )),
            literal => format!("{literal:?}"),
        };
        digest(&(self.ty(&e.ty, env), value))
    }

    fn body(&self, id: FnId) -> Option<String> {
        self.0
            .mir
            .functions
            .get(&id)
            .map(|b| mir::fmt::fingerprint(&b.0, &GenericTypeEnv::new(self.0)))
    }

    fn function(&self, id: FnId, f: &CheckedFunction) -> String {
        let p = self.0;
        let ty = |t: &Type| self.ty(t, &f.generics);
        let params = f
            .params
            .iter()
            .map(|param| {
                let binder = match p.parameter_binder(param.span) {
                    Some(ParameterBinder::Pack { slot, witness_end }) => {
                        Some(("pack", slot, witness_end))
                    }
                    Some(ParameterBinder::Owned { slot, .. }) => Some(("owned", slot, 0)),
                    None => None,
                };
                (
                    &param.name,
                    param.intent,
                    ty(&param.ty),
                    binder,
                    self.sources(&param.writeback_from),
                )
            })
            .collect::<Vec<_>>();
        let defaults = p.parameter_defaults.get(&id).map(|values| {
            values
                .iter()
                .map(|value| match value {
                    Some(ParameterDefault::Callback(shape)) => {
                        digest(&("callback", self.body(shape.function)))
                    }
                    Some(ParameterDefault::Scalar(e)) => {
                        digest(&("scalar", self.expression(e, &f.generics)))
                    }
                    Some(ParameterDefault::Present(e)) => {
                        digest(&("present", self.expression(e, &f.generics)))
                    }
                    Some(ParameterDefault::Absent) => "absent".into(),
                    None => String::new(),
                })
                .collect::<Vec<_>>()
        });
        let lending = self.lending(&f.lending);
        let accessor = f
            .accessor
            .as_ref()
            .map(|a| (a.publish_receiver, a.always, a.intent, ty(&a.ty)));
        let kernel = p.gpu.kernels.get(&id).map(|k| {
            (
                k.shape.each_ref().map(ty),
                k.strict_f32,
                format!("{:?}", k.requires),
                &k.partitioned,
                k.weaker_profile.is_some(),
            )
        });
        let device = p.gpu.device_functions.contains(&id);
        let portable = p.portable_functions.contains(&id) || p.portable_obligations.contains(&id);

        let constant = p.const_functions.contains(&id);
        let action = p.action_obligations.contains(&id);
        let body = self.needs_body(id, f).then(|| self.body(id));
        // Aggregate flags cannot distinguish which callback or type argument
        // makes a direct call suspend. Ignore discovery order and local IDs.
        let conditional = p.conditional_effects.get(&id).map(|effects| {
            let mut requirements: Vec<_> = effects
                .requirements
                .iter()
                .map(|(param, effect)| {
                    let key = match effect {
                        EffectRequirement::Callback => "callback".into(),
                        EffectRequirement::Drop => "drop".into(),
                        EffectRequirement::Method(bound, index) => {
                            let tr = &p.traits[bound.trait_id.0];
                            digest(&(
                                self.declaration(tr.span, &tr.name),
                                bound.args.iter().map(ty).collect::<Vec<_>>(),
                                &tr.methods[*index].name,
                            ))
                        }
                    };
                    (param, key)
                })
                .collect();
            requirements.sort();
            (effects.parks, effects.blocks, requirements)
        });
        digest(&(
            (
                if f.closure.is_some() {
                    p.mir.functions[&id].0.stable_key.owner_name.clone()
                } else {
                    inspect::function_name(p, id)
                },
                f.is_pub,
                (f.may_suspend, f.may_park, f.may_block, conditional),
                p.must_use_functions.contains(&id),
                format!("{:?}", f.boundary),
                params,
                ty(&f.call_type()),
                defaults,
            ),
            (lending, self.sources(&f.from_sources), accessor),
            (format!("{:?}", p.action_bounds.get(&id)), action, constant),
            (
                kernel,
                device,
                portable,
                p.gpu.strict_functions.contains(&id),
                p.gpu.portable_headers.contains_key(&id),
                p.gpu.additions(id).f64,
            ),
            body,
        ))
    }
}

pub(super) fn module_hash(p: &CheckedProgram, module: &CheckedModule) -> String {
    let facts = Facts(p);
    let owns = |span: Span| module.files.contains(&span.file);
    let mut providers = Vec::new();
    for inv in &p.provider_invariants {
        let owner = &p.structs[inv.owner().0];
        if owns(owner.span) {
            providers.push(digest(&(
                &owner.name,
                inv.contract(|op| facts.operation(op), |s| facts.sources(s)),
            )));
        }
    }
    providers.sort();
    let mut reachable_closures = std::collections::BTreeSet::new();
    let mut worklist = Vec::new();
    let mut visited = std::collections::BTreeSet::new();
    for (i, f) in p.functions.iter().enumerate() {
        let id = FnId(i);
        if owns(f.span)
            && !f.is_builtin
            && (facts.needs_body(id, f) || p.parameter_defaults.contains_key(&id))
        {
            worklist.push(id);
        }
    }
    while let Some(id) = worklist.pop() {
        if !visited.insert(id) {
            continue;
        }
        let mut refs = Vec::new();
        facts.referenced_fns(id, &mut refs);
        for callee in refs {
            let cf = &p.functions[callee.0];
            if owns(cf.span) && !cf.is_builtin {
                if cf.closure.is_some() {
                    reachable_closures.insert(callee);
                }
                worklist.push(callee);
            }
        }
    }
    let mut functions = Vec::new();
    for (i, f) in p.functions.iter().enumerate() {
        let id = FnId(i);
        if owns(f.span)
            && !f.is_builtin
            && (f.closure.is_none()
                || !f.generics.params.is_empty()
                || reachable_closures.contains(&id)
                || p.gpu.device_functions.contains(&id)
                || p.portable_obligations.contains(&id)
                || p.action_obligations.contains(&id))
        {
            let include_closure_body =
                f.closure.is_some() && reachable_closures.contains(&id) && !facts.needs_body(id, f);
            let mut summary = facts.function(id, f);
            if include_closure_body {
                summary = digest(&(summary, facts.body(id)));
            }
            functions.push(summary);
        }
    }
    functions.sort();
    let constants = p
        .consts
        .iter()
        .filter(|c| owns(c.span))
        .map(|c| {
            (
                &c.name,
                c.is_pub,
                facts.ty(&c.ty, &GenericParams::default()),
                format!("{:?}", c.value),
            )
        })
        .collect::<Vec<_>>();
    let opaques = p
        .opaques
        .iter()
        .filter(|o| owns(o.span))
        .map(|o| {
            (
                o.dependent,
                o.hidden
                    .as_ref()
                    .map(|t| facts.ty(t, &GenericParams::default())),
            )
        })
        .collect::<Vec<_>>();
    let fields = |fs: &[CheckedField], env: &GenericParams| {
        fs.iter()
            .map(|f| digest(&(&f.name, f.is_pub, facts.ty(&f.ty, env))))
            .collect::<Vec<_>>()
    };
    let structs = p
        .structs
        .iter()
        .enumerate()
        .filter(|(_, s)| owns(s.span))
        .map(|(i, s)| {
            let regions = s
                .regions
                .iter()
                .map(|r| (&r.name, &r.fields))
                .collect::<Vec<_>>();
            digest(&(
                &s.name,
                s.is_pub,
                s.is_view,
                s.repr_c,
                (
                    s.is_copy,
                    s.is_clone,
                    s.is_equal,
                    s.is_order,
                    s.is_debug,
                    s.is_hash,
                    p.zeroable_structs.contains(&StructId(i)),
                    p.must_use_structs.contains(&StructId(i)),
                ),
                fields(&s.fields, &s.generics),
                regions,
            ))
        })
        .collect::<Vec<_>>();
    let enums = p
        .enums
        .iter()
        .enumerate()
        .filter(|(_, e)| owns(e.span))
        .map(|(i, e)| {
            let variants = e
                .variants
                .iter()
                .map(|v| {
                    let payload = match &v.payload {
                        VariantPayload::Unit => digest(&"unit"),
                        VariantPayload::Tuple(ts) => digest(&(
                            "tuple",
                            ts.iter()
                                .map(|t| facts.ty(t, &e.generics))
                                .collect::<Vec<_>>(),
                        )),
                        VariantPayload::Record(fs) => digest(&("record", fields(fs, &e.generics))),
                    };
                    (&v.name, payload)
                })
                .collect::<Vec<_>>();
            digest(&(
                &e.name,
                e.is_pub,
                e.is_view,
                e.is_copy,
                e.is_clone,
                e.is_equal,
                e.is_order,
                e.is_debug,
                e.is_hash,
                p.zeroable_enums.contains(&EnumId(i)),
                p.must_use_enums.contains(&EnumId(i)),
                variants,
            ))
        })
        .collect::<Vec<_>>();
    let mut defaults = Vec::new();
    // A checked projection can change capabilities without changing the
    // spelling of a generic signature, including through a private witness.
    let projections = p
        .impls
        .iter()
        .filter(|imp| owns(imp.span) && !imp.assoc_bindings.is_empty())
        .map(|imp| {
            let env = &imp.generics;
            (
                facts.trait_ref(&imp.trait_ref, env),
                facts.ty(&imp.target_ty, env),
                imp.assoc_bindings
                    .iter()
                    .map(|(name, t)| (name, facts.ty(t, env)))
                    .collect::<Vec<_>>(),
            )
        })
        .collect::<Vec<_>>();
    let mut trait_contracts = Vec::new();
    let mut must_use_trait_methods = Vec::new();
    for (i, tr) in p.traits.iter().enumerate().filter(|(_, t)| owns(t.span)) {
        for (slot, method) in tr.methods.iter().enumerate() {
            let ty = |t: &Type| facts.ty(t, &method.generics);
            trait_contracts.push((
                &tr.name,
                &method.name,
                method.portable.map(|caps| caps.f64),
                method.params.iter().map(|a| ty(&a.ty)).collect::<Vec<_>>(),
                ty(&method.return_ty),
                method.result_header_err.as_ref().map(ty),
            ));
            if p.must_use_trait_methods.contains(&(TraitId(i), slot)) {
                must_use_trait_methods.push((&tr.name, &method.name));
            }
            if let Some(id) = method.default_body {
                defaults.push((
                    (facts.declaration(tr.span, &tr.name), &method.name),
                    facts.body(id),
                ));
            }
        }
    }
    digest(&(
        providers,
        functions,
        constants,
        opaques,
        structs,
        enums,
        defaults,
        trait_contracts,
        projections,
        must_use_trait_methods,
        &module.ambiguous_exports,
    ))
}

// A dependency-only check has no root kernels. Replay the original selection,
// not the set reachable from kernels that happen to remain in the graph.
pub(super) fn gpu_helpers(
    p: &CheckedProgram,
    modules: &[PathBuf],
    required: Option<&BTreeMap<String, String>>,
    sources: &crate::diag::SourceMap,
    hashes: &super::Hashes,
) -> BTreeMap<String, String> {
    let mut helpers = BTreeMap::new();
    let files = p
        .modules
        .iter()
        .filter(|m| modules.contains(&m.path))
        .flat_map(|m| m.files.iter().map(move |file| (*file, m)))
        .collect::<BTreeMap<_, _>>();
    for (&id, body) in &p.mir.functions {
        if required.is_none() && !p.gpu.reachable_functions.contains(&id) {
            continue;
        }
        let f = &p.functions[id.0];
        let Some(module) = files.get(&f.span.file) else {
            continue;
        };
        if f.is_builtin {
            continue;
        }
        let key = digest(&(&module.stable_path, &body.0.stable_key));
        if required.is_none_or(|r| r.contains_key(&key)) {
            // A dependency-only check revalidates declared ceilings, but not a
            // helper's inherited ceiling. MIR omits unreachable expressions and
            // folded defaults, so include the input file's existing snapshot hash
            // for those helpers, including their file-scoped import bindings.
            let snapshot = if p.portable_functions.contains(&id) || p.gpu.kernels.contains_key(&id)
            {
                None
            } else {
                hashes.get(&sources.get(f.span.file).path)
            };
            let mir = mir::fmt::fingerprint(&body.0, &GenericTypeEnv::new(p));
            helpers.insert(key, digest(&(mir, snapshot)));
        }
    }
    helpers
}
