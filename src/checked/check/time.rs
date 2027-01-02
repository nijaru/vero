use crate::mir::{self, InstKind as I, MirBuiltinOp as Builtin, MirCallTarget as Target};
type Body = mir::Body<Type, mir::Generic>;
use super::*;
use crate::checked::types::{
    MAX_STORAGE_DEPTH, enum_payload_types, find_matching_impl, substitution_fits,
};

impl Checker<'_> {
    pub(super) fn register_time(&mut self) {
        use ParamIntent::Read;
        use TimeOp::*;

        let mut scalar = |name: &str, repr: Type| {
            let id = StructId(self.checked.structs.len());
            let span = builtin_span();
            self.checked.structs.push(CheckedStruct {
                name: name.into(),
                is_pub: true,
                is_view: false,
                repr_c: false,
                is_hash: false,
                is_copy: true,
                is_clone: true,
                is_equal: true,
                is_order: true,
                is_debug: true,
                generics: GenericParams::default(),
                fields: vec![CheckedField {
                    name: "ns".into(),
                    is_pub: false,
                    ty: repr,
                    span,
                }],
                regions: Vec::new(),
                span,
            });
            id
        };
        let duration = scalar("Duration", Type::U64);
        let instant = scalar("Instant", Type::U64);
        let system = scalar("SystemTime", Type::I64);
        self.standard
            .entry("time")
            .or_default()
            .insert("SystemTime".into(), Declaration::Struct(system));
        let wall = Type::Struct(system, vec![]);
        let cancelled = self.checked.builtins.cancelled_enum;
        self.checked.builtins.duration_struct = duration;
        self.checked.builtins.instant_struct = instant;
        let d = Type::Struct(duration, vec![]);
        let i = Type::Struct(instant, vec![]);
        for (name, factor) in [
            ("ns", 1),
            ("us", 1_000),
            ("ms", 1_000_000),
            ("secs", 1_000_000_000),
        ] {
            self.register_container_intrinsic(
                name,
                d.clone(),
                None,
                vec![("n", Read, Type::U64)],
                d.clone(),
                None,
                vec![],
                BuiltinOp::Time(Duration(factor)),
            );
        }
        for (name, op, owner, extra, ret) in [
            ("as_ns", AsNs, d.clone(), None, Type::U64),
            ("as_ms", AsMs, d.clone(), None, Type::U64),
            (
                "after",
                After,
                i.clone(),
                Some(("duration", d.clone())),
                i.clone(),
            ),
            (
                "duration_since",
                Since,
                i.clone(),
                Some(("earlier", i.clone())),
                d.clone(),
            ),
            ("elapsed", Elapsed, i.clone(), None, d.clone()),
            ("unix_nanos", AsNs, wall.clone(), None, Type::I64),
            ("now", Now, i.clone(), None, i.clone()),
        ] {
            let mut inputs = vec![];
            if op != Now {
                inputs.push(("self", Read, owner.clone()));
            }
            if let Some((name, ty)) = extra {
                inputs.push((name, Read, ty));
            }
            self.register_container_intrinsic(
                name,
                owner,
                None,
                inputs,
                ret,
                None,
                vec![],
                BuiltinOp::Time(op),
            );
        }
        // Preserve the clock domain in the checked call; nominal struct IDs
        // are reassigned when only the reachable program is lowered.
        let now = self.primitive(
            BuiltinOp::Time(Now),
            Some(wall.clone()),
            io::io_function("now", vec![], wall.clone(), None),
            None,
        );
        self.primitive_flag(now, true);
        for (owner, name, ret, body) in [
            (d.clone(), "as_us", Type::U64, "return self.as_ns() / 1000"),
            (d, "as_secs", Type::U64, "return self.as_ns() / 1000000000"),
            (
                wall,
                "unix_secs",
                Type::I64,
                "let n = self.unix_nanos(); let s = n / 1000000000; return if n % 1000000000 < 0 { s - 1 } else { s }",
            ),
        ] {
            let mut f = io::io_function(
                name,
                io::params(&[("self", Read, owner.clone())]),
                ret,
                None,
            );
            f.inherent_on = Some(owner);
            self.check_io_body(&mut f, &format!("fn body() {{ {body} }}"));
            self.push_io_function(f);
        }
        for (name, param, ty, op) in [
            ("sleep", "d", Type::Struct(duration, vec![]), Sleep),
            ("sleep_until", "deadline", i, SleepUntil),
        ] {
            let id = FnId(self.checked.functions.len());
            self.register_container_intrinsic(
                name,
                ty.clone(),
                None,
                vec![(param, Read, ty)],
                Type::Void,
                Some(Type::Enum(cancelled, vec![])),
                vec![],
                BuiltinOp::Time(op),
            );
            self.checked.functions[id.0].inherent_on = None;
            match op {
                Sleep => self.checked.builtins.sleep_fn = id,
                _ => self.checked.builtins.sleep_until_fn = id,
            }
        }
    }
}

/// Effects are computed on checked bodies, including deferred expressions,
/// accessor activations, and implicit destruction of locals/fields/containers.
/// Parking (`may_park`) and synchronous OS/device blocking (`may_block`) are
/// tracked separately; user-defined `Drop.drop` hooks must satisfy neither.
pub(super) fn check_effects(program: &mut CheckedProgram) -> Result<()> {
    // Test roots participate in propagation but have no exported effect contract.
    let roots = program.functions.len() + program.mir.tests.len();
    let mut callers = vec![vec![]; roots];
    let mut park_pending = Vec::new();
    let mut block_pending = Vec::new();
    let mut park_causes = vec![None; roots];
    let mut block_causes = vec![None; roots];
    // Direct calls can discharge conditional effects using known types and callbacks.
    // Indirect calls and the exported interface must cover all instantiations.
    let mut scans = Vec::new();
    let mut direct_callers: Vec<_> = (0..roots).map(|_| Vec::new()).collect();
    let mut new_calls = Vec::new();
    let mut pending = Vec::new();
    let empty = GenericParams::default();
    let functions = program.functions.iter().enumerate().map(|(i, f)| {
        let foreign = (f.boundary.abi() == CallableAbi::C).then_some(f.span);
        (
            &f.generics,
            program.mir.functions.get(&FnId(i)),
            foreign,
            foreign,
        )
    });
    let tests = program
        .mir
        .tests
        .values()
        .map(|body| (&empty, Some(body), None, None));
    for (env, body, parks, blocks) in functions.chain(tests) {
        let mut scan = Calls {
            program,
            env,
            resolved: BTreeSet::new(),
            edges: vec![],
            direct: vec![],
            requirements: vec![],
            parks,
            blocks,
        };
        if let Some(b) = body {
            scan.scan(&b.0);
        }
        new_calls.extend(scan.direct.drain(..).map(|call| (scans.len(), call)));
        scans.push(scan);
    }
    // Decompose destruction at each call site: dropping List[T] requires
    // dropping T, not a Drop witness for List. Only parameter requirements
    // survive, so recursive wrappers reach a finite fixed point.
    // Resolving a callback or witness can itself discover a specialized
    // call. Pair each new edge with existing requirements and vice versa.
    loop {
        for (caller, call) in new_calls.drain(..) {
            let callee = call.callee.0;
            let edge = direct_callers[callee].len();
            callers[callee].push((caller, call.site));
            direct_callers[callee].push((caller, call));
            pending.extend((0..scans[callee].requirements.len()).map(|slot| (callee, edge, slot)));
        }
        let Some((callee, edge, slot)) = pending.pop() else {
            break;
        };
        let (caller, ref call) = direct_callers[callee][edge];
        let (param, requirement, _) = scans[callee].requirements[slot].clone();
        let site = call.site;
        let scan = &mut scans[caller];
        let start = scan.requirements.len();
        match (requirement, call.types.get(param)) {
            (Requirement::Callback, _) => {
                if let Some((body, value)) = call.argument(param) {
                    scan.callable(body, value, None, site);
                } else {
                    scan.unknown_dispatch(site);
                }
            }
            (_, None) => scan.unknown_dispatch(site),
            (Requirement::Drop, Some(ty)) => scan.drop_type(ty, site),
            (Requirement::Method(bound, method), Some(ty)) => {
                // Recursive forwarding can grow trait arguments at each step.
                if !substitution_fits(&bound.args, &call.types) {
                    scan.unknown_dispatch(site);
                    continue;
                }
                let bound = bound.substitute_and_normalize(program, scan.env, &call.types);
                if let Type::Param(p) = ty {
                    scan.require(*p, Requirement::Method(bound, method), site);
                } else {
                    scan.trait_call(bound.trait_id, method, ty, &bound.args, site);
                }
            }
        }
        new_calls.extend(scan.direct.drain(..).map(|call| (caller, call)));
        for slot in start..scan.requirements.len() {
            pending.extend((0..direct_callers[caller].len()).map(|edge| (caller, edge, slot)));
        }
    }
    let conditional: Vec<_> = scans
        .iter_mut()
        .map(|s| std::mem::take(&mut s.requirements))
        .collect();
    for (i, mut scan) in scans.into_iter().enumerate() {
        for (callee, site) in std::mem::take(&mut scan.edges) {
            if !conditional[callee.0].is_empty() {
                scan.unknown_dispatch(site);
            }
            callers[callee.0].push((i, site));
        }
        if let Some(span) = scan.parks {
            park_pending.push(i);
            park_causes[i] = Some(span);
        }
        if let Some(span) = scan.blocks {
            block_pending.push(i);
            block_causes[i] = Some(span);
        }
    }
    while let Some(callee) = park_pending.pop() {
        for &(caller, site) in &callers[callee] {
            if park_causes[caller].is_none() {
                park_causes[caller] = Some(site);
                park_pending.push(caller);
            }
        }
    }
    while let Some(callee) = block_pending.pop() {
        for &(caller, site) in &callers[callee] {
            if block_causes[caller].is_none() {
                block_causes[caller] = Some(site);
                block_pending.push(caller);
            }
        }
    }
    for (i, requirements) in conditional
        .into_iter()
        .take(program.functions.len())
        .enumerate()
    {
        if let Some(&(_, _, site)) = requirements.first() {
            program.conditional_effects.insert(
                FnId(i),
                ConditionalEffects {
                    parks: park_causes[i].is_some(),
                    blocks: block_causes[i].is_some(),
                    requirements: requirements.into_iter().map(|(p, r, _)| (p, r)).collect(),
                },
            );
            park_causes[i].get_or_insert(site);
            block_causes[i].get_or_insert(site);
        }
    }
    for ((function, park), block) in program
        .functions
        .iter_mut()
        .zip(park_causes)
        .zip(block_causes)
    {
        function.may_park = park.is_some();
        function.may_block = block.is_some();
        function.may_suspend = function.may_park || function.may_block;
        let is_user_drop = !function.is_builtin
            && function.impl_trait.is_some_and(|id| {
                program.impls[id.0].trait_ref.trait_id == program.builtins.drop_trait
            });
        if is_user_drop {
            if let Some(span) = block {
                return Err(invalid(
                    span,
                    "Drop.drop must be non-suspending; this operation may block",
                ));
            }
            if let Some(span) = park {
                return Err(invalid(
                    span,
                    "Drop.drop must be non-suspending; this call may suspend",
                ));
            }
        }
    }
    Ok(())
}

use EffectRequirement as Requirement;

struct DirectCall<'a> {
    callee: FnId,
    site: Span,
    types: Vec<Type>,
    args: Option<(&'a Body, Arguments<'a>)>,
}

enum Arguments<'a> {
    Call(&'a [mir::CallArg]),
    Captures(mir::EnvironmentId),
}

impl<'a> DirectCall<'a> {
    fn argument(&self, param: usize) -> Option<(&'a Body, mir::ValueId)> {
        let (body, args) = self.args.as_ref()?;
        let value = match args {
            Arguments::Call(args) => args.iter().find(|a| a.parameter == param)?.value,
            // The closure's hidden parameters precede its explicit parameters.
            Arguments::Captures(id) => body.semantics.environments[*id].captures.get(param)?.value,
        };
        Some((body, value))
    }
}

struct MethodOperands<'a> {
    body: &'a Body,
    args: &'a [mir::CallArg],
    fn_args: &'a [Type],
}

type ResolvedTarget = (FnId, Vec<Type>, Option<mir::EnvironmentId>);

struct Calls<'a> {
    program: &'a CheckedProgram,
    env: &'a GenericParams,
    edges: Vec<(FnId, Span)>,
    direct: Vec<DirectCall<'a>>,
    resolved: BTreeSet<ResolvedTarget>,
    requirements: Vec<(usize, Requirement, Span)>,
    parks: Option<Span>,
    blocks: Option<Span>,
}

impl<'a> Calls<'a> {
    fn require(&mut self, param: usize, effect: Requirement, site: Span) {
        if !self
            .requirements
            .iter()
            .any(|&(p, ref e, _)| p == param && *e == effect)
        {
            self.requirements.push((param, effect, site));
        }
    }

    fn require_method(
        &mut self,
        param: usize,
        trait_id: TraitId,
        args: &[Type],
        method: usize,
        site: Span,
    ) {
        let bound = TraitRef {
            trait_id,
            args: args.to_vec(),
        };
        self.require(param, Requirement::Method(bound, method), site);
    }

    fn unknown_dispatch(&mut self, site: Span) {
        self.parks.get_or_insert(site);
        self.blocks.get_or_insert(site);
    }

    fn drop_type(&mut self, ty: &Type, site: Span) {
        let mut pending = vec![(ty.clone(), 0)];
        let mut seen = BTreeSet::new();
        while let Some((ty, depth)) = pending.pop() {
            // Recursive fields can grow their arguments without repeating a type.
            if depth > MAX_STORAGE_DEPTH || !substitution_fits([&ty], &[]) {
                self.unknown_dispatch(site);
                return;
            }
            let ty = ty.normalize(self.program, self.env);
            if !seen.insert(ty.clone()) {
                continue;
            }
            let mut visit = |field| pending.push((field, depth + 1));
            if !ty.has_generic()
                && !matches!(ty, Type::Opaque(..))
                && let Some((imp, _)) = find_matching_impl(
                    self.program,
                    self.env,
                    self.program.builtins.drop_trait,
                    &ty,
                    &[],
                )
                && let Some((_, target)) = self.program.impls[imp.0].methods.first()
            {
                self.edges.push((*target, site));
            }
            match &ty {
                Type::Param(_) | Type::AssocProj { .. }
                    if ty.is_copy_in(self.program, self.env) => {}
                Type::Param(p) => self.require(*p, Requirement::Drop, site),
                Type::AssocProj { .. } | Type::Dyn(_) => self.unknown_dispatch(site),
                Type::Callable(sig) if sig.owned => self.unknown_dispatch(site),
                Type::Closure(shape) => {
                    for (mode, field) in &shape.fields {
                        if *mode == Acquisition::Move {
                            visit(field.clone());
                        }
                    }
                }
                Type::Opaque(id, args) => {
                    if let Some(hidden) = &self.program.opaques[id.0].hidden {
                        visit(hidden.substitute(args));
                    } else {
                        self.unknown_dispatch(site);
                    }
                }
                Type::File => {
                    self.blocks.get_or_insert(site);
                }
                Type::Struct(..) | Type::Enum(..) => {
                    if self
                        .program
                        .gpu
                        .kind(&ty)
                        .is_some_and(gpu::GpuType::owns_resource)
                    {
                        self.blocks.get_or_insert(site);
                    }
                    ty.nominal_components(self.program)
                        .into_iter()
                        .for_each(visit);
                }
                Type::Tuple(elems) => elems.iter().cloned().for_each(visit),
                Type::Array { len, .. } if len.as_const_integer() == Some(0) => {}
                Type::Array { elem, .. }
                | Type::ArenaVal(elem)
                | Type::List(elem)
                | Type::Deque(elem)
                | Type::Table(TableKind::Owned, elem)
                | Type::Pool(PoolKind::Pool, elem)
                | Type::Box(elem)
                | Type::Option(elem)
                | Type::Sync(
                    SyncKind::Arc
                    | SyncKind::Mutex
                    | SyncKind::Channel
                    | SyncKind::Sender
                    | SyncKind::Receiver
                    | SyncKind::Shared,
                    elem,
                ) => visit((**elem).clone()),
                Type::Map { key, value }
                | Type::Result {
                    ok: key,
                    err: value,
                } => {
                    visit((**key).clone());
                    visit((**value).clone());
                }
                _ => {}
            }
        }
    }

    fn table_equality(&mut self, owner: &Type, site: Span) {
        let equal = self.program.builtins.equal_trait;
        self.trait_call(equal, 0, owner.hash_table_key(), &[], site);
        if let Type::Map { value, .. } = owner {
            self.trait_call(equal, 0, value, &[], site);
        }
    }

    fn map_dispatch(&mut self, key: &Type, site: Span) {
        let b = self.program.builtins;
        self.trait_call(b.hash_trait, 0, key, &[], site);
        self.trait_call(b.equal_trait, 0, key, &[], site);
    }

    fn function(
        &mut self,
        id: FnId,
        type_args: &[Type],
        site: Span,
        body: &'a Body,
        args: &'a [mir::CallArg],
    ) {
        self.direct.push(DirectCall {
            callee: id,
            site,
            types: type_args.to_vec(),
            args: Some((body, Arguments::Call(args))),
        });
    }

    fn resolved_call(
        &mut self,
        callee: FnId,
        types: Vec<Type>,
        site: Span,
        captures: Option<(&'a Body, mir::EnvironmentId)>,
    ) {
        if self
            .resolved
            .insert((callee, types.clone(), captures.map(|(_, id)| id)))
        {
            self.direct.push(DirectCall {
                callee,
                types,
                site,
                args: captures.map(|(body, id)| (body, Arguments::Captures(id))),
            });
        }
    }

    fn trait_call(&mut self, id: TraitId, method: usize, recv: &Type, args: &[Type], site: Span) {
        self.dispatch(id, method, recv, args, site, None);
    }

    fn dispatch(
        &mut self,
        id: TraitId,
        method: usize,
        recv: &Type,
        args: &[Type],
        site: Span,
        operands: Option<MethodOperands<'a>>,
    ) {
        let definition = &self.program.traits[id.0].methods[method];
        if definition.portable.is_some() {
            // All witnesses have passed the portable ceiling, even under an
            // abstract receiver or when a default method is selected.
            return;
        }
        let recv = &recv.normalize(self.program, self.env);
        if id == self.program.builtins.text_sink_trait
            && let Type::Struct(adapter, sub) = recv
            && *adapter == self.program.builtins.writer_sink
        {
            self.trait_call(self.program.builtins.write_trait, 0, &sub[0], &[], site);
            return;
        }
        let traits = self.program.builtins;
        if let Type::Param(param) = recv
            && id != traits.drop_trait
            && (operands.is_some()
                || [traits.write_trait, traits.hash_trait, traits.equal_trait].contains(&id))
        {
            if let Some(call) = &operands
                && [
                    traits.display_trait,
                    traits.structural_debug(),
                    traits.debug_trait,
                ]
                .contains(&id)
            {
                self.sink(call.body.operand_ty(call.args[1].value), site);
            }
            self.require_method(*param, id, args, method, site);
            return;
        }
        if recv.has_generic()
            || matches!(recv, Type::Opaque(..))
            || args.iter().any(Type::has_generic)
        {
            if id != self.program.builtins.drop_trait {
                self.unknown_dispatch(site);
            }
        } else if let Some((imp, subst)) =
            find_matching_impl(self.program, self.env, id, recv, args)
        {
            let method = self.program.impls[imp.0]
                .methods
                .iter()
                .find_map(|(n, f)| (*n == definition.name).then_some(*f));
            let (target, mut subst) = match method {
                Some(target) => (target, subst),
                None => (
                    definition
                        .default_body
                        .expect("checked trait implementation"),
                    std::iter::once(recv.clone())
                        .chain(args.iter().cloned())
                        .collect(),
                ),
            };
            // Preserve the actual operands for both overrides and inherited
            // defaults. Method type arguments follow the witness substitution.
            if let Some(call) = operands {
                subst.extend_from_slice(call.fn_args);
                self.function(target, &subst, site, call.body, call.args);
                return;
            }
            // Printing and abstract Display calls account for their sink
            // separately. The scalar intrinsic has no other effect.
            if self.program.functions[target.0].is_builtin
                && let [call] = self.program.mir.functions[&target]
                    .0
                    .semantics
                    .calls
                    .as_slice()
                && let Target::Builtin(Builtin::Checked(op)) = &call.target
            {
                match op {
                    BuiltinOp::DisplayScalar(_) => return,
                    BuiltinOp::HashTableEqual(_) => return self.table_equality(recv, site),
                    _ => {}
                }
            }
            self.resolved_call(target, subst, site, None);
        } else {
            let b = self.program.builtins;
            if id == b.partial_order_trait {
                if !matches!(recv, Type::F32 | Type::F64) {
                    self.trait_call(b.order_trait, 0, recv, &[], site);
                }
                return;
            }
            if [b.equal_trait, b.order_trait, b.clone_trait, b.hash_trait].contains(&id) {
                let fields = match recv {
                    Type::Struct(s, sub) => self.program.structs[s.0]
                        .fields
                        .iter()
                        .map(|f| f.ty.substitute(sub))
                        .collect(),
                    Type::Enum(e, sub) => enum_payload_types(&self.program.enums[e.0], sub),
                    Type::Tuple(fields) => fields.clone(),
                    Type::Array { elem, .. } | Type::Option(elem) | Type::Box(elem) => {
                        vec![(**elem).clone()]
                    }
                    Type::Span(elem) | Type::MutSpan(elem)
                        if id == b.equal_trait || id == b.order_trait =>
                    {
                        vec![(**elem).clone()]
                    }
                    Type::Result { ok, err } => vec![(**ok).clone(), (**err).clone()],
                    _ => vec![],
                };
                for field in fields {
                    self.trait_call(id, method, &field, args, site);
                }
            } else if id != b.drop_trait && id != b.hasher_trait {
                self.unknown_dispatch(site);
            }
        }
    }

    fn sink(&mut self, sink: &Type, site: Span) {
        let tr = self.program.builtins.text_sink_trait;
        if let Type::Param(p) = sink {
            self.require_method(*p, tr, &[], 0, site);
        } else {
            self.trait_call(tr, 0, sink, &[], site);
        }
    }

    fn is_capture(&self, b: &Body, index: usize) -> bool {
        let mir::BodyOwner::Function { id, .. } = b.owner else {
            return false;
        };
        self.program.functions[id.0]
            .closure
            .as_ref()
            .is_some_and(|c| index < c.capture_count)
    }

    fn callable(&mut self, b: &'a Body, callee: mir::ValueId, direct: Option<FnId>, site: Span) {
        if let Some(id) = direct
            && self.program.functions[id.0].generics.params.is_empty()
            && self.program.functions[id.0].closure.is_none()
        {
            self.edges.push((id, site));
        } else if let Some(place) = b.operand_place(callee)
            && place.projections.is_empty()
            && let mir::LocalKind::Param { index, intent } = b.locals[place.root].kind
            // A serial callback is captured exclusively even if the outer
            // parameter is read-only. Resolve it via the environment operand.
            && (intent == ParamIntent::Read || self.is_capture(b, index))
            && matches!(b.operand_ty(callee), Type::Callable(_))
        {
            self.require(index, Requirement::Callback, site);
        } else if let Some(ids) = targets(b, callee) {
            for (id, types, env) in ids {
                self.resolved_call(id, types, site, env.map(|e| (b, e)));
            }
        } else {
            self.unknown_dispatch(site);
        }
    }

    fn scan(&mut self, b: &'a Body) {
        use mir::ObligationOp as Effect;
        for block in b.blocks.iter() {
            if let mir::Terminator::OpenAccessor(id) = block.terminator {
                let open = &b.semantics.opens[id];
                self.function(
                    open.accessor,
                    &open.type_args,
                    b.semantics.provenance.opens[&id],
                    b,
                    &[],
                );
            }
            for inst in &block.instructions {
                let site = b.source.span(inst.origin);
                let id = match inst.kind {
                    I::Effect(Effect::EnterScope { .. } | Effect::DrainScope { .. })
                    | I::JoinTask(_) => {
                        self.parks.get_or_insert(site);
                        continue;
                    }
                    I::Effect(Effect::DrainGpu { .. }) => {
                        self.blocks.get_or_insert(site);
                        continue;
                    }
                    I::Effect(Effect::DropLocal { local }) => {
                        self.drop_type(&b.locals[local].ty, site);
                        continue;
                    }
                    I::Effect(Effect::DropValue { value }) => {
                        self.drop_type(b.operand_ty(value), site);
                        continue;
                    }
                    I::Store(store_id) => {
                        if let mir::StoreTarget::Place(place) = b.semantics.stores[store_id].target
                            && b.locals[b.places[place].root].mutable
                        {
                            self.drop_type(&b.places[place].ty, site);
                        }
                        continue;
                    }
                    I::Spawn { direct, .. } => {
                        self.edges.push((direct, site));
                        continue;
                    }
                    I::Call(id) => id,
                    _ => continue,
                };
                let call = &b.semantics.calls[id];
                let args = &*call.args;
                match &call.target {
                    Target::Function { id, type_args } => {
                        self.function(*id, type_args, site, b, args)
                    }
                    Target::TraitMethod {
                        trait_id,
                        method_index,
                        receiver_ty,
                        trait_args,
                        fn_args,
                    } => self.dispatch(
                        *trait_id,
                        *method_index,
                        receiver_ty,
                        trait_args,
                        site,
                        Some(MethodOperands {
                            body: b,
                            args,
                            fn_args,
                        }),
                    ),
                    Target::Callable { callee, direct, .. } => {
                        self.callable(b, *callee, *direct, site);
                    }
                    Target::DynMethod { .. } => self.unknown_dispatch(site),
                    Target::Erase(_) => (),
                    Target::Builtin(op) => match op {
                        Builtin::GpuSubmit { .. } | Builtin::GpuDownload { .. } => {
                            self.blocks.get_or_insert(site);
                        }
                        Builtin::MapEntryFactory { direct, .. } => {
                            let key = b.operand_ty(args[0].value).hash_table_key();
                            self.map_dispatch(key, site);
                            self.drop_type(key, site);
                            self.callable(b, args[2].value, *direct, site);
                        }
                        Builtin::Checked(BuiltinOp::Net(op)) if op.may_suspend() => {
                            self.parks.get_or_insert(site);
                        }
                        Builtin::Checked(BuiltinOp::Io(op)) if op.may_block() => {
                            self.blocks.get_or_insert(site);
                            self.parks.get_or_insert(site);
                        }
                        Builtin::Checked(BuiltinOp::Hosted(op)) if op.may_block() => {
                            self.blocks.get_or_insert(site);
                            self.parks.get_or_insert(site);
                        }
                        Builtin::Checked(
                            BuiltinOp::Time(TimeOp::Sleep | TimeOp::SleepUntil)
                            | BuiltinOp::TaskJoin
                            | BuiltinOp::Sync(SyncOp::Hosted(
                                HostedSyncOp::Lock
                                | HostedSyncOp::Send
                                | HostedSyncOp::Recv
                                | HostedSyncOp::Checkpoint,
                            )),
                        ) => {
                            self.parks.get_or_insert(site);
                        }
                        Builtin::Checked(BuiltinOp::Gpu(op)) if op.may_block() => {
                            self.blocks.get_or_insert(site);
                        }
                        Builtin::Checked(
                            BuiltinOp::GpuSubmit(..)
                            | BuiltinOp::Compute(
                                ComputeOp::Accelerator
                                | ComputeOp::MapToHost { .. }
                                | ComputeOp::MapReduce { .. }
                                | ComputeOp::HistogramU8,
                            ),
                        ) => {
                            self.blocks.get_or_insert(site);
                        }
                        Builtin::Checked(BuiltinOp::HashTableEqual(_)) => {
                            self.table_equality(b.operand_ty(args[0].value), site);
                        }
                        Builtin::Checked(op @ (BuiltinOp::Map(..) | BuiltinOp::Set(..))) => {
                            let owner = b.operand_ty(args[0].value);
                            let key = owner.hash_table_key();
                            self.map_dispatch(key, site);
                            // Replacement and unused defaults destroy whole entries.
                            // Map.remove returns the value; Set.remove returns the key.
                            match op {
                                BuiltinOp::Map(
                                    MapOp::Insert | MapOp::InsertRecover | MapOp::EntryOrInsert,
                                    _,
                                )
                                | BuiltinOp::Set(SetOp::Insert | SetOp::InsertRecover, _) => {
                                    self.drop_type(owner, site);
                                }
                                BuiltinOp::Map(MapOp::Remove, _) => self.drop_type(key, site),
                                _ => {}
                            }
                        }
                        Builtin::Checked(
                            BuiltinOp::Drop
                            | BuiltinOp::List(ListOp::Clear | ListOp::Truncate | ListOp::Resize)
                            | BuiltinOp::Deque(DequeOp::Clear),
                        ) => {
                            self.drop_type(b.operand_ty(args[0].value), site);
                        }
                        Builtin::Checked(
                            op @ (BuiltinOp::Traverse { .. }
                            | BuiltinOp::HashTraverse { .. }
                            | BuiltinOp::SimdChunksVisit { .. }),
                        ) => {
                            // Retain destroys rejected entries. Consuming iteration
                            // destroys the unvisited remainder on early exit.
                            if matches!(
                                op,
                                BuiltinOp::HashTraverse {
                                    item: EntryVisit::EntryMut,
                                    intent: ParamIntent::Read,
                                    ..
                                } | BuiltinOp::HashTraverse {
                                    intent: ParamIntent::Take,
                                    ..
                                } | BuiltinOp::Traverse {
                                    intent: ParamIntent::Take,
                                    ..
                                }
                            ) {
                                self.drop_type(b.operand_ty(args[0].value), site);
                            }
                            self.callable(b, args[1].value, None, site);
                        }
                        Builtin::Checked(BuiltinOp::SequenceReorder(ReorderOp::Sort(..))) => self
                            .trait_call(
                                self.program.builtins.order_trait,
                                0,
                                b.operand_ty(args[0].value).element().unwrap(),
                                &[],
                                site,
                            ),
                        Builtin::Checked(BuiltinOp::SequenceReorder(ReorderOp::SortBy(..))) => {
                            self.callable(b, args[1].value, None, site);
                        }
                        Builtin::Checked(BuiltinOp::DisplayScalar(_)) => {
                            self.sink(b.operand_ty(args[1].value), site);
                        }
                        Builtin::Checked(BuiltinOp::WriteSink(_)) => {
                            self.require_method(0, self.program.builtins.write_trait, &[], 0, site);
                        }
                        Builtin::Checked(BuiltinOp::Print { .. }) => {
                            let has_target = args.iter().any(|arg| {
                                matches!(
                                    arg.parameter,
                                    crate::checked::print_slot::SINK
                                        | crate::checked::print_slot::WRITER
                                )
                            });
                            if !has_target {
                                self.blocks.get_or_insert(site);
                            }
                            let traits = self.program.builtins;
                            for arg in args {
                                if crate::checked::print_slot::renders(arg.parameter) {
                                    self.trait_call(
                                        traits.display_trait,
                                        0,
                                        b.operand_ty(arg.value),
                                        &[],
                                        site,
                                    );
                                } else if arg.parameter == crate::checked::print_slot::SINK {
                                    self.sink(b.operand_ty(arg.value), site);
                                } else if arg.parameter == crate::checked::print_slot::WRITER {
                                    self.trait_call(
                                        traits.write_trait,
                                        0,
                                        b.operand_ty(arg.value),
                                        &[],
                                        site,
                                    );
                                }
                            }
                        }
                        Builtin::Checked(_) => (),
                    },
                }
            }
        }
    }
}

// Follow every incoming SSA edge and immutable initializer. A single
// unresolved arm invalidates the whole set, even through nested joins.
fn targets(b: &Body, callee: mir::ValueId) -> Option<BTreeSet<ResolvedTarget>> {
    let mut work = vec![callee];
    let mut seen = BTreeSet::new();
    let mut ids = BTreeSet::new();
    while let Some(v) = work.pop() {
        if !seen.insert(v) {
            continue;
        }
        if let Type::Closure(shape) = b.operand_ty(v) {
            if let Some(I::MakeEnvironment(id)) = b.definition(v) {
                ids.insert((shape.function, shape.type_args.clone(), Some(*id)));
                continue;
            }
            // A borrowed literal is materialized in a mutable backing temp.
            // Follow its initializer, not just the closure's function type.
            if !b.operand_place(v).is_some_and(|p| {
                let local = &b.locals[p.root];
                p.projections.is_empty()
                    && (!local.mutable || matches!(local.kind, mir::LocalKind::Temp))
            }) {
                ids.insert((shape.function, shape.type_args.clone(), None));
                continue;
            }
        }
        if let Some(I::Call(id)) = b.definition(v)
            && let call = &b.semantics.calls[*id]
            && matches!(call.target, Target::Erase(mir::ErasureKind::Callable(_)))
        {
            work.push(call.args.first()?.value);
            continue;
        }
        if !matches!(b.operand_ty(v), Type::FnPointer(_) | Type::Closure(_)) {
            return None;
        }
        let prior = work.len();
        match b.values[v].kind {
            mir::ValueKind::BlockParam { block, index } => {
                for bb in b.blocks.iter() {
                    for edge in bb.terminator.edges(&b.semantics) {
                        if edge.target == block {
                            work.push(*edge.arguments.get(index as usize)?);
                        }
                    }
                }
            }
            _ => match b.definition(v)? {
                I::Constant(c) => {
                    let mir::MirConstantValue::FunctionAddress { id, type_args } =
                        &b.semantics.constants[*c].value
                    else {
                        return None;
                    };
                    ids.insert((*id, type_args.to_vec(), None));
                    continue;
                }
                I::Acquire(_) | I::AddressOf(_) => {
                    let p = b.operand_place(v)?;
                    if !p.projections.is_empty()
                        || (b.locals[p.root].mutable
                            && !matches!(b.operand_ty(v), Type::Closure(_)))
                    {
                        return None;
                    }
                    for store in b.semantics.stores.iter() {
                        if let mir::StoreTarget::Place(place) = store.target
                            && b.places[place].root == p.root
                        {
                            work.push(store.value);
                        }
                    }
                }
                _ => return None,
            },
        }
        if work.len() == prior {
            return None;
        }
    }
    (!ids.is_empty()).then_some(ids)
}
