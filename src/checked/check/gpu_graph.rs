//! Keep host reachability separate from kernel effects. A helper using device
//! addressing cannot be invoked through an ordinary host call or function value.
use super::*;
use crate::checked::gpu::GpuType;
use crate::mir::{
    self, InstKind as I, MirBuiltinOp as Builtin, MirCallTarget as Target, Terminator,
};

#[derive(Default)]
struct Uses {
    edges: Vec<(FnId, Span)>,
    device: Option<Span>,
    strict_f32: bool,
}

pub(super) fn check(program: &mut CheckedProgram) -> Result<()> {
    let functions = &program.mir.functions;
    let uses: Vec<_> = program
        .functions
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let mut uses = Uses::default();
            if !f.is_builtin
                && let Some(body) = functions.get(&FnId(i))
            {
                uses.scan(program, &body.0);
            }
            uses
        })
        .collect();
    let mut tests = Vec::new();
    for t in program.mir.tests.values() {
        let mut u = Uses::default();
        u.scan(program, &t.0);
        tests.push(u);
    }
    let mut reachable = BTreeSet::new();
    for (&root, kernel) in &mut program.gpu.kernels {
        let mut seen = BTreeSet::new();
        let mut work = vec![root];
        while let Some(id) = work.pop() {
            if !seen.insert(id) {
                continue;
            }
            kernel.strict_f32 |= uses[id.0].strict_f32;
            for &(callee, site) in &uses[id.0].edges {
                if let Some(profile) = kernel.weaker_profile
                    && program.portable_functions.contains(&callee)
                {
                    let f = &program.functions[callee.0];
                    let mut error = invalid(
                        site,
                        format!("kernel cannot weaken strict portable function '{}'", f.name),
                    );
                    error
                        .related
                        .push((profile, "weaker numerical profile requested here".into()));
                    error.related.push((
                        program
                            .gpu
                            .portable_headers
                            .get(&callee)
                            .copied()
                            .unwrap_or(f.span),
                        "strict portable function declared here".into(),
                    ));
                    return Err(error);
                }
                work.push(callee);
            }
        }
        reachable.extend(seen);
        if let Some(site) = kernel.weaker_profile {
            return Err(invalid(site, "unsupported kernel numerical profile"));
        }
    }
    let mut device: BTreeSet<_> = program.gpu.kernels.keys().copied().collect();
    for (i, u) in uses.iter().enumerate() {
        if let Some(span) = u.device {
            if !reachable.contains(&FnId(i))
                || program.functions[i].boundary != FunctionBoundary::Safe
            {
                return Err(invalid(
                    span,
                    "Host cannot address Device or Workgroup storage (device-only operation)",
                ));
            }
            device.insert(FnId(i));
        }
    }
    let mut changed = true;
    while changed {
        changed = false;
        for (i, u) in uses.iter().enumerate() {
            if let Some((_, span)) = u.edges.iter().find(|(id, _)| device.contains(id)) {
                if !reachable.contains(&FnId(i))
                    || program.functions[i].boundary != FunctionBoundary::Safe
                {
                    return Err(invalid(
                        *span,
                        "Host cannot call a helper that accesses Device or Workgroup storage",
                    ));
                }
                changed |= device.insert(FnId(i));
            }
        }
    }
    for u in tests {
        if let Some(span) = u.device.or_else(|| {
            u.edges
                .iter()
                .find(|(id, _)| device.contains(id))
                .map(|(_, span)| *span)
        }) {
            return Err(invalid(
                span,
                "Host cannot address Device or Workgroup storage",
            ));
        }
    }
    for id in &device {
        let f = &program.functions[id.0];
        if f.impl_trait.is_some() || program.const_functions.contains(id) {
            return Err(invalid(
                f.span,
                "device-only helpers cannot implement a host trait or const interface",
            ));
        }
    }
    program.mir.host_functions.retain(|id| !device.contains(id));
    program.mir.device_functions.clone_from(&device);
    program.gpu.reachable_functions.extend(reachable);
    program.gpu.device_functions = device;
    Ok(())
}

impl Uses {
    fn place(
        &mut self,
        p: &CheckedProgram,
        b: &mir::Body<Type, mir::Generic>,
        place: &mir::Place<Type>,
        site: Span,
    ) {
        let mut ty = b.locals[place.root].ty.clone();
        for pr in &place.projections {
            ty = match pr {
                mir::PlaceProjection::Index { .. } => {
                    if matches!(
                        p.gpu.kind(&ty),
                        Some(GpuType::Span | GpuType::MutSpan | GpuType::Tile | GpuType::TileRow)
                    ) {
                        self.device = Some(site);
                        break;
                    }
                    ty.element().cloned().unwrap_or(Type::Void)
                }
                mir::PlaceProjection::Field(i) => field(p, &ty, *i),
                mir::PlaceProjection::DerefBox => match ty {
                    Type::Box(t) => *t,
                    _ => Type::Void,
                },
                mir::PlaceProjection::Column(_, ty) => ty.clone(),
                mir::PlaceProjection::DerefPlaceRef | mir::PlaceProjection::Region(_) => ty,
                mir::PlaceProjection::VariantPayload { .. } => Type::Void,
            };
        }
    }

    fn scan(&mut self, p: &CheckedProgram, b: &mir::Body<Type, mir::Generic>) {
        self.strict_f32 = b.strict_f32();
        let tables = &b.semantics;
        for block in b.blocks.iter() {
            for inst in &block.instructions {
                let site = b.source.span(inst.origin);
                let mut edge = |id| self.edges.push((id, site));
                match inst.kind {
                    I::Acquire(a) => self.place(p, b, &b.places[tables.accesses[a].place], site),
                    I::AddressOf(place) | I::MakeSpan { place, .. } => {
                        self.place(p, b, &b.places[place], site)
                    }
                    I::LoadIndex { base, .. } => {
                        self.place(p, b, &b.places[base], site);
                        self.index(p, &b.places[base].ty, site);
                    }
                    I::StoreIndex { base, .. } => self.index(p, b.operand_ty(base), site),
                    I::Store(id) => {
                        let store = &tables.stores[id];
                        if let mir::StoreTarget::Place(place) = store.target {
                            self.place(
                                p,
                                b,
                                &b.places[place],
                                tables
                                    .provenance
                                    .assignments
                                    .get(&id)
                                    .copied()
                                    .unwrap_or(site),
                            );
                        }
                    }
                    I::Device(_) => self.device = Some(site),
                    I::Constant(c) => {
                        if let mir::MirConstantValue::FunctionAddress { id, .. } =
                            &tables.constants[c].value
                        {
                            edge(*id);
                        }
                    }
                    I::MakeEnvironment(e) => {
                        if let Type::Closure(shape) = &tables.environments[e].env_ty {
                            edge(shape.function);
                        }
                    }
                    I::Spawn { direct, .. } => edge(direct),
                    I::Call(id) => {
                        let call = &tables.calls[id];
                        match &call.target {
                            Target::Function { id, .. } => edge(*id),
                            Target::Callable {
                                direct: Some(id), ..
                            } => edge(*id),
                            Target::TraitMethod {
                                trait_id,
                                method_index,
                                ..
                            } => {
                                let method = &p.traits[trait_id.0].methods[*method_index];
                                if method.portable.is_some() {
                                    // Before specialization any checked witness can be selected.
                                    for imp in &p.impls {
                                        if imp.trait_ref.trait_id == *trait_id
                                            && let Some(id) = imp
                                                .methods
                                                .iter()
                                                .find(|(name, _)| *name == method.name)
                                                .map(|(_, id)| *id)
                                                .or(method.default_body)
                                        {
                                            self.edges.push((id, site));
                                        }
                                    }
                                }
                            }
                            Target::Builtin(op) => {
                                if let Builtin::Checked(BuiltinOp::Gpu(op)) = op
                                    && op.device_only()
                                {
                                    self.device = Some(site);
                                }
                                op.visit_callees(|id| self.edges.push((id, site)));
                            }
                            _ => (),
                        }
                    }
                    _ => (),
                }
            }
            if let Terminator::OpenAccessor(id) = block.terminator {
                let open = &tables.opens[id];
                self.edges
                    .push((open.accessor, tables.provenance.opens[&id]));
            }
        }
    }
    fn index(&mut self, p: &CheckedProgram, ty: &Type, site: Span) {
        if matches!(
            p.gpu.kind(ty),
            Some(GpuType::Span | GpuType::MutSpan | GpuType::Tile | GpuType::TileRow)
        ) {
            self.device = Some(site);
        }
    }
}

fn field(p: &CheckedProgram, ty: &Type, i: usize) -> Type {
    match ty {
        Type::Tuple(items) => items[i].clone(),
        Type::Struct(id, args) => p.structs[id.0].fields[i].ty.substitute(args),
        Type::ArenaVal(t) | Type::Pool(PoolKind::PoolView, t) => field(p, t, i),
        _ => Type::Void,
    }
}
