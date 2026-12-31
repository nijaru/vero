use crate::mir::{self, InstKind as I, MirBuiltinOp as Builtin, MirCallTarget as Target};
type Body = mir::Body<Type, mir::Generic>;
use super::*;
use crate::checked::types::{enum_payload_types, find_matching_impl};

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
    // Keep direct dispatch on a type parameter separate from unconditional
    // effects. A concrete caller supplies its witness; an indirect caller
    // and the generic interface must still account for any implementation.
    let mut scans = Vec::new();
    let mut dispatch = Vec::new();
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
            edges: vec![],
            direct: vec![],
            dispatch: vec![],
            parks,
            blocks,
        };
        if let Some(b) = body {
            scan.scan(&b.0);
        }
        dispatch.push(std::mem::take(&mut scan.dispatch));
        scans.push(scan);
    }
    // Forward witness requirements through generic wrappers to a fixed point.
    // Each caller has finitely many parameter / trait slot pairs, even in cycles.
    loop {
        let mut changed = false;
        for (i, scan) in scans.iter().enumerate() {
            for (callee, site, types) in &scan.direct {
                for (param, tr, method, _) in dispatch[callee.0].clone() {
                    if let Some(Type::Param(p)) = types.get(param)
                        && !dispatch[i]
                            .iter()
                            .any(|&(q, t, m, _)| (q, t, m) == (*p, tr, method))
                    {
                        dispatch[i].push((*p, tr, method, *site));
                        changed = true;
                    }
                }
            }
        }
        if !changed {
            break;
        }
    }
    for (i, mut scan) in scans.into_iter().enumerate() {
        for (callee, site, types) in std::mem::take(&mut scan.direct) {
            callers[callee.0].push((i, site));
            for &(param, tr, method, _) in &dispatch[callee.0] {
                if let Some(ty) = types.get(param) {
                    if !matches!(ty, Type::Param(_)) {
                        scan.trait_call(tr, method, ty, &[], site);
                    }
                } else {
                    scan.unknown_dispatch(site);
                }
            }
        }
        for (callee, site) in std::mem::take(&mut scan.edges) {
            if !dispatch[callee.0].is_empty() {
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
    for (i, requirements) in dispatch.iter().enumerate() {
        if let Some((_, _, _, site)) = requirements.first() {
            park_causes[i].get_or_insert(*site);
            block_causes[i].get_or_insert(*site);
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

struct Calls<'a> {
    program: &'a CheckedProgram,
    env: &'a GenericParams,
    edges: Vec<(FnId, Span)>,
    direct: Vec<(FnId, Span, Vec<Type>)>,
    dispatch: Vec<(usize, TraitId, usize, Span)>,
    parks: Option<Span>,
    blocks: Option<Span>,
}

impl<'a> Calls<'a> {
    fn unknown_dispatch(&mut self, site: Span) {
        self.parks.get_or_insert(site);
        self.blocks.get_or_insert(site);
    }

    fn drop_type(&mut self, ty: &Type, site: Span, seen: &mut BTreeSet<Type>) {
        let ty = ty.normalize(self.program, self.env);
        if !seen.insert(ty.clone()) {
            return;
        }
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
            Type::File => {
                self.blocks.get_or_insert(site);
            }
            Type::Struct(id, args) => {
                if self
                    .program
                    .gpu
                    .types
                    .get(id)
                    .is_some_and(|(gt, _)| *gt == crate::checked::gpu::GpuType::Completion)
                {
                    self.blocks.get_or_insert(site);
                }
                for field in &self.program.structs[id.0].fields {
                    self.drop_type(&field.ty.substitute(args), site, seen);
                }
            }
            Type::Enum(id, args) => {
                for payload in enum_payload_types(&self.program.enums[id.0], args) {
                    self.drop_type(&payload, site, seen);
                }
            }
            Type::Tuple(elems) => {
                for elem in elems {
                    self.drop_type(elem, site, seen);
                }
            }
            Type::Array { elem, .. }
            | Type::List(elem)
            | Type::Deque(elem)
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
            ) => self.drop_type(elem, site, seen),
            Type::Map { key, value }
            | Type::Result {
                ok: key,
                err: value,
            } => {
                self.drop_type(key, site, seen);
                self.drop_type(value, site, seen);
            }
            _ => {}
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

    fn function(&mut self, id: FnId, type_args: &[Type], site: Span) {
        let f = &self.program.functions[id.0];
        if f.is_builtin {
            // Resolve key effects at the concrete call rather than inheriting
            // the generic hash-table wrapper's conservative effect.
            let body = &self.program.mir.functions[&id].0;
            if let [call] = body.semantics.calls.as_slice()
                && let Target::Builtin(Builtin::Checked(op)) = &call.target
            {
                let owner = || body.operand_ty(call.args[0].value);
                match op {
                    BuiltinOp::HashTableEqual(_) => {
                        let owner = owner()
                            .substitute(type_args)
                            .normalize(self.program, self.env);
                        self.table_equality(&owner, site);
                        return;
                    }
                    BuiltinOp::Map(..) | BuiltinOp::Set(..) => {
                        let key = owner()
                            .hash_table_key()
                            .substitute(type_args)
                            .normalize(self.program, self.env);
                        self.map_dispatch(&key, site);
                        return;
                    }
                    _ => {}
                }
            }
        }
        if type_args.is_empty() {
            self.edges.push((id, site));
        } else {
            self.direct.push((id, site, type_args.to_vec()));
        }
    }

    fn trait_call(&mut self, id: TraitId, method: usize, recv: &Type, args: &[Type], site: Span) {
        let definition = &self.program.traits[id.0].methods[method];
        if definition.portable {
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
        if let Type::Param(param) = recv
            && args.is_empty()
            && id == self.program.builtins.write_trait
        {
            self.dispatch.push((*param, id, method, site));
            return;
        }
        if recv.has_generic()
            || matches!(recv, Type::Opaque(..))
            || args.iter().any(Type::has_generic)
        {
            if id != self.program.builtins.drop_trait {
                self.unknown_dispatch(site);
            }
        } else if let Some((imp, _)) = find_matching_impl(self.program, self.env, id, recv, args) {
            let method = self.program.impls[imp.0]
                .methods
                .iter()
                .find_map(|(n, f)| (*n == definition.name).then_some(*f))
                .or(definition.default_body);
            let target = method.expect("checked trait implementation");
            // Printing and abstract Display calls account for their sink
            // separately. The scalar intrinsic has no other effect.
            if self.program.functions[target.0].is_builtin
                && let [call] = self.program.mir.functions[&target]
                    .0
                    .semantics
                    .calls
                    .as_slice()
                && matches!(
                    call.target,
                    Target::Builtin(Builtin::Checked(BuiltinOp::DisplayScalar(_)))
                )
            {
                return;
            }
            self.edges.push((target, site));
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
            self.dispatch.push((*p, tr, 0, site));
        } else {
            self.trait_call(tr, 0, sink, &[], site);
        }
    }

    fn callable(&mut self, b: &Body, callee: mir::ValueId, direct: Option<FnId>, site: Span) {
        if let Some(id) = direct {
            self.edges.push((id, site));
        } else if let Some(ids) = targets(b, callee) {
            self.edges.extend(ids.into_iter().map(|id| (id, site)));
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
                        let ty = b.locals[local].ty.clone();
                        self.drop_type(&ty, site, &mut BTreeSet::new());
                        continue;
                    }
                    I::Effect(Effect::DropValue { value }) => {
                        let ty = b.operand_ty(value).clone();
                        self.drop_type(&ty, site, &mut BTreeSet::new());
                        continue;
                    }
                    I::Store(store_id) => {
                        if let mir::StoreTarget::Place(place) = b.semantics.stores[store_id].target
                            && b.locals[b.places[place].root].mutable
                        {
                            let ty = b.places[place].ty.clone();
                            self.drop_type(&ty, site, &mut BTreeSet::new());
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
                    Target::Function { id, type_args } => self.function(*id, type_args, site),
                    Target::TraitMethod {
                        trait_id,
                        method_index,
                        receiver_ty,
                        trait_args,
                        fn_args,
                    } => {
                        // Method arguments carry the sink witness even when the
                        // receiver itself is concrete (e.g. scalar Display).
                        if !fn_args.is_empty()
                            && !receiver_ty.has_generic()
                            && let Some((imp, mut subst)) = find_matching_impl(
                                self.program,
                                self.env,
                                *trait_id,
                                receiver_ty,
                                trait_args,
                            )
                            && let Some((_, id)) =
                                self.program.impls[imp.0].methods.iter().find(|(name, _)| {
                                    *name
                                        == self.program.traits[trait_id.0].methods[*method_index]
                                            .name
                                })
                        {
                            subst.extend_from_slice(fn_args);
                            self.function(*id, &subst, site);
                        } else if let Type::Param(param) = receiver_ty
                            && trait_args.is_empty()
                            && *trait_id != self.program.builtins.drop_trait
                            && !self.program.traits[trait_id.0].methods[*method_index].portable
                        {
                            let traits = self.program.builtins;
                            if [
                                traits.display_trait,
                                traits.structural_debug(),
                                traits.debug_trait,
                            ]
                            .contains(trait_id)
                            {
                                self.sink(b.operand_ty(args[1].value), site);
                            }
                            self.dispatch.push((*param, *trait_id, *method_index, site));
                        } else {
                            self.trait_call(
                                *trait_id,
                                *method_index,
                                receiver_ty,
                                trait_args,
                                site,
                            );
                        }
                    }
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
                            self.map_dispatch(b.operand_ty(args[0].value).hash_table_key(), site);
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
                        Builtin::Checked(
                            BuiltinOp::Gpu(
                                crate::checked::gpu::GpuOp::Wait
                                | crate::checked::gpu::GpuOp::Download,
                            )
                            | BuiltinOp::GpuSubmit(..)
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
                        Builtin::Checked(BuiltinOp::Map(..) | BuiltinOp::Set(..)) => {
                            self.map_dispatch(b.operand_ty(args[0].value).hash_table_key(), site);
                        }
                        Builtin::Checked(
                            BuiltinOp::Traverse { .. }
                            | BuiltinOp::HashTraverse { .. }
                            | BuiltinOp::SimdChunksVisit { .. },
                        ) => self.callable(b, args[1].value, None, site),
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
                            self.dispatch
                                .push((0, self.program.builtins.write_trait, 0, site));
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
fn targets(b: &Body, callee: mir::ValueId) -> Option<BTreeSet<FnId>> {
    let mut work = vec![callee];
    let mut seen = BTreeSet::new();
    let mut ids = BTreeSet::new();
    while let Some(v) = work.pop() {
        if !seen.insert(v) {
            continue;
        }
        if let Type::Closure(shape) = b.operand_ty(v) {
            ids.insert(shape.function);
            continue;
        }
        if !matches!(b.operand_ty(v), Type::FnPointer(_)) {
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
                    let mir::MirConstantValue::FunctionAddress { id, .. } =
                        b.semantics.constants[*c].value
                    else {
                        return None;
                    };
                    ids.insert(id);
                    continue;
                }
                I::Acquire(_) | I::AddressOf(_) => {
                    let p = b.operand_place(v)?;
                    if !p.projections.is_empty() || b.locals[p.root].mutable {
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
