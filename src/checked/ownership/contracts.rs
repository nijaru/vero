//! Contract queries shared by checked operations and MIR lowering.
use super::*;
use crate::mir::semantics::{ElementWrite, SpawnPlan};
use std::borrow::Cow;

#[derive(Default)]
struct ResultContract<'a> {
    sources: Cow<'a, [DependencySource]>,
    bounds: Cow<'a, [LendingBound]>,
}

fn declared_args(target: &CallTarget) -> Cow<'_, [Type]> {
    match target {
        CallTarget::Function(_, args) => Cow::Borrowed(args),
        CallTarget::TraitMethod {
            receiver_ty,
            trait_args,
            fn_args,
            ..
        } => Cow::Owned(
            std::iter::once(receiver_ty)
                .chain(trait_args)
                .chain(fn_args)
                .cloned()
                .collect(),
        ),
        CallTarget::DynMethod {
            params, trait_args, ..
        } => Cow::Owned(
            std::iter::once(&params[0].ty)
                .chain(trait_args)
                .cloned()
                .collect(),
        ),
        _ => Cow::Borrowed(&[]),
    }
}

pub(crate) fn part(program: &CheckedProgram, p: &Projection) -> Part {
    match p {
        Projection::BoxPayload => Part::BoxPayload,
        Projection::Field(i) => Part::Field(*i),
        Projection::Column(i, _) => Part::Column(*i),
        Projection::Index(i) => Part::Index(match &i.kind {
            CheckedExprKind::Literal(Constant::Integer(n)) => Some(*n),
            CheckedExprKind::Const(id) => match program.consts[id.0].value {
                Constant::Integer(n) => Some(n),
                _ => None,
            },
            _ => None,
        }),
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Contracts<'a> {
    pub program: &'a CheckedProgram,
    pub generics: &'a GenericParams,
    pub locals: &'a [CheckedLocal],
}

#[derive(Default)]
pub(crate) struct Changes {
    pub writes: Vec<Write>,
    pub elements: Vec<(ExprId, ElementWrite)>,
}
pub(crate) struct Required {
    pub argument: Operand,
    pub allowed: Vec<Transfer>,
    pub span: Span,
    pub bound: LendingBound,
    pub projection: bool,
}
pub(crate) struct Write {
    pub argument: Operand,
    pub captured_assignment: Option<bool>,
    pub place: Option<Footprint>,
    pub deref_projections: Vec<usize>,
    pub carriers: Vec<Path>,
    pub sources: Vec<Path>,
    pub incoming: Vec<Transfer>,
    pub rebind: Option<ExprId>,
    pub descriptor: bool,
    pub span: Span,
}

pub(crate) enum CallResult {
    Split(Operand, Option<i128>),
    Transfer(Vec<Transfer>, Vec<(Path, bool)>),
}
impl Write {
    // Only this half of an entry can be rebound. Restrict the old
    // sources too: widening all of self would mix keys into values.
    fn map_field(mut self, field: usize) -> Option<Self> {
        let path = vec![Part::Field(field)];
        self.carriers.retain(|p| p.starts_with(&path));
        self.sources = vec![path];
        (!self.carriers.is_empty()).then_some(self)
    }
}

impl Contracts<'_> {
    pub(crate) fn acquisition(
        expr: &CheckedExpr,
        acquisition: Acquisition,
    ) -> (Acquisition, Option<bool>) {
        let column = match &expr.kind {
            CheckedExprKind::Place(place) => place.projections.last(),
            CheckedExprKind::Project(_, projection) => Some(projection),
            _ => None,
        };
        // Passing a column descriptor by value transfers the reborrow, not
        // a part of the table owner. Form the reborrow even for value bindings.
        let column = match column {
            Some(Projection::Column(_, ty)) => Some(matches!(ty, Type::MutSpan(_))),
            _ => None,
        };
        let acquisition = if let Some(mutable) = column {
            if mutable && acquisition != Acquisition::Read {
                Acquisition::MutSpan
            } else {
                Acquisition::Span
            }
        } else {
            acquisition
        };
        (acquisition, column)
    }
    pub(crate) fn access(
        &self,
        ty: &Type,
        path: Path,
        acquisition: Acquisition,
        span: Span,
        carry_backing: bool,
        column: bool,
    ) -> crate::mir::semantics::Access {
        crate::mir::semantics::Access {
            path,
            acquisition,
            span,
            // A stream lends its own storage, never a view stored inside it.
            // Loading the enclosing span's origin as a second, stored view
            // would discard the split authority of the indexed reborrow.
            carry: ty.may_carry_view(self.program, self.generics)
                || (carry_backing
                    && !matches!(ty, Type::Struct(id, _) if self.program.builtins.net.is_some_and(|net| net.stream == *id))),
            descriptor: matches!(ty, Type::Table(TableKind::Shared | TableKind::Exclusive, _))
                || (!column
                    && matches!(
                        ty,
                        Type::Span(_)
                            | Type::MutSpan(_)
                            | Type::Str
                            | Type::Pool(PoolKind::PoolView, _)
                    ))
                || matches!(
                    self.program.gpu.kind(ty),
                    Some(super::super::gpu::GpuType::Span | super::super::gpu::GpuType::MutSpan)
                ),
            shared_backing: loans::only_shared_backing(self.program, self.generics, ty),
            // Locking lends a guard tied to the owner's lifetime, not
            // a loan of the protected payload through the mutex handle.
            lifetime_only: matches!(
                ty,
                Type::Arena | Type::Scope | Type::Sync(SyncKind::Mutex, _)
            ) && acquisition == Acquisition::Read,
            loan: carry_backing || matches!(acquisition, Acquisition::Mut | Acquisition::MutSpan),
        }
    }

    pub(super) fn place(&self, value: &CheckedExpr) -> Option<Footprint> {
        let p = value.place()?;
        Some(Footprint {
            root: p.root,
            path: p
                .projections
                .iter()
                .map(|p| part(self.program, p))
                .collect(),
        })
    }
    pub(crate) fn inspected(
        &self,
        expr: &CheckedExpr,
        acquisition: Option<Acquisition>,
    ) -> InspectedExpr {
        let (call, arguments) = match &expr.kind {
            CheckedExprKind::Call(target, args) => (
                Some(target.clone()),
                args.iter().map(|a| a.acquisition).collect(),
            ),
            CheckedExprKind::WithProjection {
                accessor,
                type_args,
                args,
                ..
            } => (
                Some(CallTarget::Function(*accessor, type_args.clone())),
                args.iter().map(|a| a.acquisition).collect(),
            ),
            _ => (None, Vec::new()),
        };
        InspectedExpr {
            span: expr.span,
            target: match &expr.kind {
                CheckedExprKind::Place(place) if place.projections.is_empty() => {
                    let local = &self.locals[place.root.0];
                    Some(inspect::SourceTarget::Local(local.span, local.name.clone()))
                }
                CheckedExprKind::FunctionAddress(id, _) => Some(
                    inspect::SourceTarget::Declaration(Declaration::Function(*id)),
                ),
                CheckedExprKind::Const(id) => {
                    Some(inspect::SourceTarget::Declaration(Declaration::Const(*id)))
                }
                CheckedExprKind::Record(id, _) => {
                    Some(inspect::SourceTarget::Declaration(Declaration::Struct(*id)))
                }
                CheckedExprKind::Variant(VariantId::Enum(id, index), _) => {
                    Some(inspect::SourceTarget::EnumVariant(*id, *index))
                }
                _ => call.as_ref().and_then(inspect::SourceTarget::call),
            },
            ty: expr.ty.clone(),
            origins: OriginSet::new(),
            loans: Vec::new(),
            acquisition,
            call,
            arguments,
            captures: match &expr.kind {
                CheckedExprKind::Closure(captures) => captures
                    .iter()
                    .filter_map(|c| {
                        let place = c.value.place()?;
                        Some(InspectedCapture {
                            name: c.name.clone(),
                            root: place.root,
                            path: place
                                .projections
                                .iter()
                                .map(|p| match p {
                                    Projection::Field(i) => Part::Field(*i),
                                    Projection::BoxPayload => Part::BoxPayload,
                                    Projection::Column(i, _) => Part::Column(*i),
                                    Projection::Index(_) => Part::Index(None),
                                })
                                .collect(),
                            intent: c.intent,
                            formation: c.formation,
                            accesses: c.accesses.clone(),
                        })
                    })
                    .collect(),
                _ => Vec::new(),
            },
        }
    }

    pub(super) fn mode_for_source(source: &DependencySource) -> TransferMode {
        if !source.operation.is_empty() {
            TransferMode::Project(lending::Key::source(source), Box::new(TransferMode::Whole))
        } else if !source.kind.inherited() {
            TransferMode::Whole
        } else if source.selector.is_empty() {
            TransferMode::WholeValue
        } else {
            TransferMode::Selector(source.selector.clone())
        }
    }

    fn const_int(&self, expr: &CheckedExpr) -> Option<i128> {
        match &expr.kind {
            CheckedExprKind::Literal(Constant::Integer(n)) => Some(*n),
            CheckedExprKind::Const(id) => match self.program.consts[id.0].value {
                Constant::Integer(n) => Some(n),
                _ => None,
            },
            CheckedExprKind::Unary(UnaryOp::Negate, inner) => self.const_int(inner).map(|n| -n),
            _ => None,
        }
    }

    fn slice_window(&self, args: &[CheckedArgument]) -> Option<(Option<i128>, Option<i128>)> {
        let range_arg = args.iter().find(|a| a.parameter == 1)?;
        match &range_arg.value.kind {
            CheckedExprKind::Range {
                start,
                end,
                inclusive,
            } => {
                let rel_start = match start {
                    Some(expr) => self.const_int(expr),
                    None => Some(0),
                };
                let rel_len = match (rel_start, end) {
                    (Some(s), Some(expr)) => {
                        self.const_int(expr).map(|e| e - s + i128::from(*inclusive))
                    }
                    _ => None,
                };
                Some((rel_start, rel_len))
            }
            _ => None,
        }
    }

    // Preserve the binder coordinates of the header chosen for the result.
    // Trait declarations use [Self, trait arguments..., method arguments...];
    // overrides use [impl arguments..., method arguments...].
    fn result_contract<'a>(&'a self, target: &'a CallTarget) -> ResultContract<'a> {
        let mut impl_args = None;
        let (sources, lending) = match target {
            CallTarget::Function(id, _) => {
                let f = &self.program.functions[id.0];
                (&f.from_sources, &f.lending)
            }
            CallTarget::Callable { signature, .. } => {
                (&signature.effects.from, &signature.effects.lending)
            }
            CallTarget::TraitMethod {
                trait_id,
                method_index,
                ..
            }
            | CallTarget::DynMethod {
                trait_id,
                method_index,
                ..
            } => {
                if let CallTarget::TraitMethod {
                    receiver_ty,
                    trait_args,
                    fn_args,
                    ..
                } = target
                    && let Some((f, mut subst)) =
                        self.method_override(receiver_ty, *trait_id, *method_index, trait_args)
                {
                    subst.extend_from_slice(fn_args);
                    impl_args = Some(subst);
                    (&f.from_sources, &f.lending)
                } else {
                    let method = &self.program.traits[trait_id.0].methods[*method_index];
                    (&method.from_sources, &method.lending)
                }
            }
            CallTarget::Builtin(_) | CallTarget::Erase(_) => return ResultContract::default(),
        };
        let mut result = ResultContract {
            sources: Cow::Borrowed(sources),
            bounds: Cow::Borrowed(lending.bounds(None)),
        };
        let projected = sources.iter().any(|s| s.resolved.is_some());
        if projected || !result.bounds.is_empty() {
            let args = impl_args
                .map(Cow::Owned)
                .unwrap_or_else(|| declared_args(target));
            if !args.is_empty() {
                let mut map =
                    |t: &Type| t.substitute_and_normalize(self.program, self.generics, &args);
                if projected {
                    for source in result.sources.to_mut() {
                        source.map_types(&mut map);
                    }
                }
                if !result.bounds.is_empty() {
                    for bound in result.bounds.to_mut() {
                        bound.map_types(&mut map);
                    }
                }
            }
        }
        result
    }

    fn input_bounds<'a>(&'a self, target: &'a CallTarget, input: usize) -> Cow<'a, [LendingBound]> {
        let bounds = lending::input_bounds(self.program, target, input);
        if bounds.is_empty() {
            return Cow::Borrowed(bounds);
        }
        let args = declared_args(target);
        if args.is_empty() {
            return Cow::Borrowed(bounds);
        }
        let mut bounds = bounds.to_vec();
        for bound in &mut bounds {
            bound
                .map_types(&mut |t| t.substitute_and_normalize(self.program, self.generics, &args));
        }
        Cow::Owned(bounds)
    }

    fn arg_backs(&self, target: &CallTarget, arg: &CheckedArgument) -> bool {
        match target {
            CallTarget::Erase(_) => arg.parameter == 0,
            CallTarget::Callable { .. }
            | CallTarget::Function(..)
            | CallTarget::TraitMethod { .. }
            | CallTarget::DynMethod { .. } => self
                .result_contract(target)
                .sources
                .iter()
                .any(|s| s.references(arg.parameter)),
            CallTarget::Builtin(BuiltinOp::Gpu(op)) => match op {
                super::super::gpu::GpuOp::Span
                | super::super::gpu::GpuOp::SpanMut
                | super::super::gpu::GpuOp::AsSpan
                | super::super::gpu::GpuOp::Tabulate(_) => arg.parameter == 0,
                super::super::gpu::GpuOp::Partition => arg.parameter == 1,
                _ => false,
            },
            CallTarget::Builtin(op) => {
                arg.parameter == 0
                    && matches!(
                        op,
                        BuiltinOp::Span
                            | BuiltinOp::SpanMut
                            | BuiltinOp::MutView
                            | BuiltinOp::Slice { .. }
                            | BuiltinOp::SplitAt
                            | BuiltinOp::BytesView
                            | BuiltinOp::Raw(RawOp::FromRawParts)
                            | BuiltinOp::Get
                            | BuiltinOp::Table(TableOp::Span | TableOp::SpanMut | TableOp::SplitAt)
                    )
            }
        }
    }

    /// Whether this argument's view was synthesized by a call-site
    /// coercion (`Array`/`List` to `Span`/`MutSpan`) rather than being a
    /// descriptor value in its own right. The checked argument keeps the
    /// owner's type with a `Span`/`MutSpan` acquisition.
    fn coerced_view(arg: &CheckedArgument) -> bool {
        matches!(arg.acquisition, Acquisition::Span | Acquisition::MutSpan)
            && matches!(arg.value.ty, Type::Array { .. } | Type::List(_))
    }

    fn result_transfers(
        &self,
        target: &CallTarget,
        args: &[CheckedArgument],
        result: &Type,
        mut sources: Cow<'_, [DependencySource]>,
        deps: &mut Vec<Transfer>,
    ) {
        match target {
            CallTarget::TraitMethod {
                trait_id,
                method_index,
                ..
            }
            | CallTarget::DynMethod {
                trait_id,
                method_index,
                ..
            } => {
                // Substitution can reveal new alternatives inside a generic
                // result (notably Cursor[Result[T, E]]). Resolve their lending
                // keys separately so a publication for Ok cannot cover Err.
                let method = &self.program.traits[trait_id.0].methods[*method_index];
                super::super::check::lending::receiver_sources(
                    &method.params,
                    result,
                    sources.to_mut(),
                );
            }
            CallTarget::Builtin(_) | CallTarget::Erase(_) => {
                for arg in args.iter().filter(|arg| self.arg_backs(target, arg)) {
                    deps.push(self.builtin_transfer(target, args, arg));
                }
                return;
            }
            _ => {}
        }
        // Expand each result source once. A substitution can contribute
        // loans from several arguments to the same result component.
        for source in sources.iter() {
            let mut add = |arg: &CheckedArgument, mut mode: TransferMode| {
                if arg.parameter == 0 {
                    // A publication describes a set of origins, not a
                    // correspondence between receiver and result fields.
                    if source.kind != SourceKind::Shape
                        && !matches!(target, CallTarget::Callable { .. })
                        && let Some(key) =
                            lending::Key::call(self.program, target, &source.component)
                    {
                        mode = TransferMode::Project(key, Box::new(mode));
                    }
                    if let Some(p) = regions::call_parameter(self.program, target, 0)
                        && matches!(p.ty, Type::Dyn(_))
                        && lending::input_bounds(self.program, target, 0).is_empty()
                        && !source.operation.is_empty()
                    {
                        mode = TransferMode::Whole;
                    }
                }
                let mut transfer = Transfer {
                    slot: Operand::Expr(arg.value.id),
                    component: source.component.clone(),
                    mode,
                    place: self.place(Self::receiver_value(&arg.value)),
                    // `from` does not promise an identity mapping.
                    window: Some((None, None)),
                    coerced: Self::coerced_view(arg),
                };
                self.record_application(target, args, arg, &mut transfer);
                if source.kind == SourceKind::Shape {
                    transfer.mode = TransferMode::Shape(Box::new(transfer.mode));
                }
                deps.push(transfer);
            };
            self.substitute(args, source, lending::Use::Result, &mut add);
        }
    }

    fn builtin_transfer(
        &self,
        target: &CallTarget,
        args: &[CheckedArgument],
        arg: &CheckedArgument,
    ) -> Transfer {
        let mode = match target {
            CallTarget::Builtin(BuiltinOp::Span | BuiltinOp::SpanMut | BuiltinOp::Slice { .. })
                if matches!(arg.value.ty, Type::Array { .. } | Type::List(_)) =>
            {
                TransferMode::SequenceStorage
            }
            CallTarget::Builtin(BuiltinOp::Get) => TransferMode::Selector(vec![Part::Index(None)]),
            CallTarget::Erase(_) => TransferMode::EraseBorrow,
            _ => TransferMode::Whole,
        };
        let window = match target {
            CallTarget::Builtin(BuiltinOp::Raw(RawOp::FromRawParts)) => Some((None, None)),
            CallTarget::Builtin(BuiltinOp::Slice { .. }) => {
                Some(self.slice_window(args).unwrap_or_default())
            }
            _ => None,
        };
        Transfer {
            slot: Operand::Expr(arg.value.id),
            component: Vec::new(),
            mode,
            place: self.place(Self::receiver_value(&arg.value)),
            window,
            coerced: Self::coerced_view(arg),
        }
    }

    // An implicit dyn coercion changes dispatch, not the receiver place.
    fn receiver_value(value: &CheckedExpr) -> &CheckedExpr {
        match &value.kind {
            CheckedExprKind::Call(CallTarget::Erase(_), args) => &args[0].value,
            _ => value,
        }
    }

    fn writeback_transfers(
        &self,
        args: &[CheckedArgument],
        sources: &[DependencySource],
    ) -> Vec<Transfer> {
        sources
            .iter()
            .filter_map(|source| {
                let arg = args.iter().find(|a| a.parameter == source.param)?;
                Some(Transfer {
                    component: Vec::new(),
                    slot: Operand::Expr(arg.value.id),
                    mode: Self::mode_for_source(source),
                    place: self.place(Self::receiver_value(&arg.value)),
                    window: Some((None, None)),
                    coerced: Self::coerced_view(arg),
                })
            })
            .collect()
    }

    // Requirements are simultaneous, including references to later named
    // arguments. Check acquired snapshots before mutate_arguments adds growth.
    pub(crate) fn requirements(
        &self,
        args: &[CheckedArgument],
        target: &CallTarget,
    ) -> Vec<Required> {
        let mut requirements = vec![];
        let projection = matches!(target, CallTarget::Function(f, _) if self.program.functions[f.0].accessor.is_some());
        for arg in args {
            for bound in self
                .input_bounds(target, arg.parameter)
                .iter()
                .filter(|b| !b.growth)
            {
                // A requirement compares existing publications, not a new
                // writeback. Keep the original span-window identity.
                let mut allowed = self.writeback_transfers(args, &bound.sources);
                for source in &mut allowed {
                    source.window = None;
                }
                requirements.push(Required {
                    allowed,
                    argument: Operand::Expr(arg.value.id),
                    span: arg.value.span,
                    bound: bound.clone(),
                    projection,
                });
            }
        }
        requirements
    }

    fn map_deposit(&self, args: &[CheckedArgument], source: &DependencySource) -> Vec<Transfer> {
        // A literal factory runs only on a miss. Its result may
        // depend on a subset of its captures, not on unrelated effects
        // such as incrementing a counter. Indirect factories use their
        // public environment contract.
        if source.kind == SourceKind::Broad
            && let Some(make) = args.iter().find(|a| a.parameter == source.param)
            && let (Type::Closure(shape), CheckedExprKind::Closure(captures)) =
                (&make.value.ty, &make.value.kind)
            && !shape.signature.owned
        {
            return self.program.functions[shape.function.0]
                .from_sources
                .iter()
                .map(|s| {
                    let value = &captures[s.param].value;
                    Transfer {
                        slot: Operand::Expr(value.id),
                        component: vec![],
                        mode: Self::mode_for_source(s),
                        place: self.place(value),
                        window: Some((None, None)),
                        coerced: false,
                    }
                })
                .collect();
        }
        self.writeback_transfers(args, std::slice::from_ref(source))
    }

    // Intrinsics can deposit into one half of an entry without touching
    // the other. Ordinary helpers still use their public writeback bounds.
    fn map_changes(
        &self,
        target: &CallTarget,
        args: &[CheckedArgument],
        receiver: &CheckedExpr,
        place: &Footprint,
        sources: &[DependencySource],
    ) -> Option<Changes> {
        let visits_mutably = match target {
            CallTarget::Function(id, _) => {
                let f = &self.program.functions[id.0];
                if !f.is_builtin || !matches!(f.inherent_on, Some(Type::Map { .. })) {
                    return None;
                }
                f.map_visitor() == Some(ParamIntent::Mut)
            }
            CallTarget::Builtin(BuiltinOp::HashTraverse {
                item: EntryVisit::EntryMut,
                intent,
                ..
            }) => *intent == ParamIntent::Mut,
            _ => return None,
        };
        let plan = |field, incoming| {
            self.writeback_plan(place.clone(), receiver, &[], incoming, false)
                .and_then(|w| w.map_field(field))
        };
        let mut changes = Changes::default();
        // Deposits take key and value in slots 1 and 2. A read probe
        // never appears in the receiver's writeback sources.
        for source in sources {
            changes
                .writes
                .extend(plan(source.param - 1, self.map_deposit(args, source)));
        }
        let stores_key = |visitor: &CheckedArgument| match &visitor.value.ty {
            Type::Closure(shape) => shape.signature.effects.writes.contains_key(&1),
            _ => true, // An indirect visitor may use the full published contract.
        };
        if visits_mutably
            && args
                .iter()
                .find(|arg| arg.parameter == 1)
                .is_some_and(stores_key)
            && let Some(mut write) = plan(1, vec![])
        {
            write.sources.push(vec![Part::Field(0)]);
            changes.writes.push(write);
        }
        Some(changes)
    }

    pub(crate) fn changes(
        &self,
        args: &[CheckedArgument],
        target: &CallTarget,
        arg: &CheckedArgument,
    ) -> Changes {
        let mut changes = Changes::default();
        let opaque = !matches!(target, CallTarget::Builtin(_));
        let reorder = matches!(target, CallTarget::Builtin(BuiltinOp::SequenceReorder(_)));
        let (sources, grants, borrowed_range) =
            regions::call_writebacks(self.program, target, arg.parameter);
        let accesses = || regions::receiver_accesses(grants, arg.value.span);
        let receiver = Self::receiver_value(&arg.value);
        let incoming = || {
            let mut incoming = self.writeback_transfers(args, sources);
            incoming.extend(self.publications(
                args,
                &self.input_bounds(target, arg.parameter),
                true,
            ));
            incoming
        };
        // Forming a writable span borrows the owner without changing its
        // elements. Widen the owner only when the consuming operation can
        // redistribute them. Existing descriptors use rebind_elements below.
        if (opaque || reorder)
            && arg.acquisition == Acquisition::MutSpan
            && matches!(arg.value.ty, Type::Array { .. } | Type::List(_))
            && let Some(place) = self.place(&arg.value)
        {
            self.writeback(&mut changes, place, &arg.value, &[], incoming(), true);
        } else if arg.acquisition == Acquisition::Mut
            && !borrowed_range
            && let Some(place) = self.place(receiver)
            && !matches!(arg.value.ty, Type::Callable(_) | Type::Closure(_))
            && !matches!(place.path.last(), Some(Part::Column(_)))
        {
            if arg.parameter == 0
                && matches!(receiver.ty, Type::Map { .. })
                && let Some(map) = self.map_changes(target, args, receiver, &place, sources)
            {
                return map;
            }
            let mut access = accesses();
            // Unbounded destinations may read all incoming regions. Widen
            // them before any grant-local source becomes visible. Bounded
            // grants then read and write only their own disjoint fields.
            let mut bounded = Vec::new();
            for (a, grant) in access.iter_mut().zip(grants) {
                if !grant.writeback_from.is_empty() {
                    bounded.push((a.clone(), &grant.writeback_from));
                    a.acquisition = Acquisition::Read;
                }
            }
            if bounded.is_empty() || access.iter().any(|a| a.acquisition == Acquisition::Mut) {
                self.writeback(
                    &mut changes,
                    place.clone(),
                    receiver,
                    &access,
                    incoming(),
                    opaque,
                );
            }
            for (destination, terms) in bounded {
                let incoming = self.writeback_transfers(args, terms);
                self.writeback(
                    &mut changes,
                    place.clone(),
                    receiver,
                    &[destination],
                    incoming,
                    opaque,
                );
            }
        } else if matches!(
            arg.acquisition,
            Acquisition::Move | Acquisition::Copy | Acquisition::Mut
        ) && (borrowed_range || arg.value.place().is_none())
        {
            // A range parameter borrows the elements, not the descriptor
            // slot. Resolve publication through the acquired view just as
            // for an explicit slice, without rebinding the caller's view.
            let incoming = incoming();
            let carriers = carrier_paths(self.program, self.generics, &arg.value.ty);
            if !incoming.is_empty() && !carriers.is_empty() {
                changes.writes.push(Write {
                    captured_assignment: None,
                    place: None,
                    rebind: None,
                    argument: Operand::Expr(arg.value.id),
                    deref_projections: Vec::new(),
                    carriers,
                    sources: Vec::new(),
                    incoming,
                    descriptor: true,
                    span: arg.value.span,
                });
            }
        } else if matches!(arg.acquisition, Acquisition::Move | Acquisition::Copy)
            && let Some(place) = self.place(&arg.value)
            && !matches!(place.path.last(), Some(Part::Column(_)))
            && !sources.is_empty()
        {
            // A take descriptor transfers ownership of the descriptor,
            // not its referent: publication through it is a writeback
            // into the surviving referent cells.
            self.writeback(
                &mut changes,
                place,
                &arg.value,
                &accesses(),
                incoming(),
                false,
            );
        }
        // Run element rebinding after declared writebacks so nested
        // descriptors keep their pre-call slice bounds during writeback
        // resolution. A mutable loop lends each element to its callback,
        // which can also write through nested descriptors. Reorders only
        // permute one level of elements.
        if opaque
            || matches!(
                target,
                CallTarget::Builtin(BuiltinOp::Traverse {
                    intent: ParamIntent::Mut,
                    ..
                })
            )
        {
            self.rebind_elements(&mut changes, &arg.value, arg.acquisition, grants);
        } else if reorder
            && arg.acquisition == Acquisition::MutSpan
            && let Type::MutSpan(elem) = arg.value.ty.normalize(self.program, self.generics)
            && elem.may_carry_view(self.program, self.generics)
        {
            changes.elements.push((
                arg.value.id,
                ElementWrite {
                    sources: Vec::new(),
                    path: Vec::new(),
                    elem,
                    span: arg.value.span,
                    recurse: false,
                },
            ));
        }
        changes
    }
    // A helper or scoped callback may rebind an element through a
    // writable descriptor, even when it takes the descriptor by value.
    fn rebind_elements(
        &self,
        changes: &mut Changes,
        value: &CheckedExpr,
        acquisition: Acquisition,
        grants: &[RegionGrant],
    ) {
        if !matches!(
            acquisition,
            Acquisition::Mut | Acquisition::Move | Acquisition::MutSpan
        ) {
            return;
        }
        for (path, elem) in loans::mutable_elements(self.program, self.generics, &value.ty) {
            if elem.may_carry_view(self.program, self.generics) {
                let sources = if grants.is_empty() {
                    Vec::new()
                } else {
                    let Some(grant) = grants.iter().find(|g| {
                        g.intent == ProjectionIntent::Mut
                            && paths_overlap(self.program, &[Part::Region(g.region)], &path)
                    }) else {
                        continue;
                    };
                    if grant.writeback_from.is_empty() {
                        grants.iter().map(|g| g.region).collect()
                    } else {
                        vec![grant.region]
                    }
                };
                changes.elements.push((
                    value.id,
                    ElementWrite {
                        sources,
                        path,
                        elem,
                        span: value.span,
                        recurse: true,
                    },
                ));
            }
        }
    }

    fn visit_input(&self, input: VisitInput, captures: &[Capture]) -> (Operand, Option<Footprint>) {
        match input {
            VisitInput::Map(id) => (Operand::Expr(id), None),
            VisitInput::Capture(i) => {
                let value = &captures[i].value;
                (Operand::Expr(value.id), self.place(value))
            }
        }
    }

    pub(crate) fn capture_changes(&self, capture: &Capture, captures: &[Capture]) -> Changes {
        let mut changes = Changes::default();
        self.rebind_elements(&mut changes, &capture.value, capture.formation, &[]);
        let moved = capture.formation == Acquisition::Move;
        if (capture.formation == Acquisition::Mut || (moved && !capture.writebacks.is_empty()))
            && !matches!(capture.value.ty, Type::Callable(_) | Type::Closure(_))
        {
            let place = self.place(&capture.value).unwrap();
            let incoming = capture
                .writebacks
                .iter()
                .map(|wb| {
                    let (slot, place) = self.visit_input(wb.param, captures);
                    Transfer {
                        slot,
                        component: Vec::new(),
                        mode: match wb.visit_guard {
                            None => wb.mode.clone(),
                            Some(guard) => {
                                let guard = match guard {
                                    VisitGuard::Transient => VisitGuard::Transient,
                                    VisitGuard::Exit(index) => {
                                        let slot = captures[index]
                                            .value
                                            .place()
                                            .expect("visitor exit slot");
                                        VisitGuard::Exit(slot.root)
                                    }
                                };
                                TransferMode::Guarded(guard, Box::new(wb.mode.clone()))
                            }
                        },
                        place,
                        window: Some((None, None)),
                        coerced: false,
                    }
                })
                .collect();
            // The scoped callback may run before its loan is released. Account
            // for its possible writeback now, without assuming it is invoked.
            if let Some(mut write) =
                self.writeback_plan(place, &capture.value, &capture.accesses, incoming, !moved)
            {
                if moved {
                    if !write.descriptor {
                        return changes;
                    }
                    // Only the incoming descriptor's referents survive the move.
                    write.place = None;
                    write.captured_assignment =
                        Some(capture.writebacks.iter().any(|w| w.assignment));
                }
                changes.writes.push(write);
            }
        }
        changes
    }

    fn writeback(
        &self,
        changes: &mut Changes,
        place: Footprint,
        value: &CheckedExpr,
        accesses: &[CaptureAccess],
        incoming: Vec<Transfer>,
        rebind: bool,
    ) {
        if let Some(write) = self.writeback_plan(place, value, accesses, incoming, rebind) {
            changes.writes.push(write);
        }
    }

    pub(super) fn writeback_plan(
        &self,
        place: Footprint,
        value: &CheckedExpr,
        accesses: &[CaptureAccess],
        incoming: Vec<Transfer>,
        rebind: bool,
    ) -> Option<Write> {
        let ty = &value.ty;
        let carriers = if accesses.is_empty() {
            carrier_paths(self.program, self.generics, ty)
        } else {
            accesses
                .iter()
                .filter(|access| access.acquisition == Acquisition::Mut)
                .flat_map(|access| {
                    regions::writeback_carriers(self.program, self.generics, ty, &access.path)
                })
                .collect()
        };
        if !carriers.is_empty() {
            let sources = accesses.iter().map(|access| access.path.clone()).collect();
            Some(Write {
                captured_assignment: None,
                place: Some(place),
                argument: Operand::Expr(value.id),
                rebind: rebind.then_some(value.id),
                // Replacing a view may change its backing, but cannot publish
                // the new backing into scalar cells of the old range.
                descriptor: matches!(ty, Type::Table(TableKind::Exclusive, _))
                    || loans::mutable_elements(self.program, self.generics, ty).any(
                        |(path, elem)| {
                            elem.may_carry_view(self.program, self.generics)
                                && carriers
                                    .iter()
                                    .any(|c| paths_overlap(self.program, c, &path))
                        },
                    ),
                deref_projections: self
                    .deref_projections(value.place().expect("checked writeback place")),
                carriers,
                sources,
                incoming,
                span: value.span,
            })
        } else {
            None
        }
    }
    pub(crate) fn borrows(
        &self,
        target: &CallTarget,
        arg: &CheckedArgument,
        result: &Type,
        args: &[CheckedArgument],
    ) -> bool {
        if let Some(op) = gpu::submission(target) {
            return gpu::protect(self.program, op, arg);
        }
        if let CallTarget::Function(id, _) = target
            && self.program.functions[id.0].accessor.is_some()
        {
            return arg.parameter == 0
                || match arg.acquisition {
                    Acquisition::Copy | Acquisition::Move => false,
                    Acquisition::Mut => self.program.functions[id.0]
                        .params
                        .iter()
                        .any(|p| p.writeback_sources().any(|s| s.param == arg.parameter)),
                    _ => true,
                };
        }
        if arg.acquisition != Acquisition::Mut {
            return !matches!(arg.acquisition, Acquisition::Copy | Acquisition::Move);
        }
        // A by-value input forwards its payload; only a mutable acquisition
        // needs the substituted result or a writeback to borrow its storage.
        (!loans::result_carriers(self.program, self.generics, result).is_empty()
            && self.arg_backs(target, arg))
            || args.iter().any(|other| {
                let (common, grants, _) =
                    regions::call_writebacks(self.program, target, other.parameter);
                common
                    .iter()
                    .chain(grants.iter().flat_map(|g| &g.writeback_from))
                    .any(|s| s.param == arg.parameter)
            })
    }

    pub(crate) fn result(
        &self,
        target: &CallTarget,
        args: &[CheckedArgument],
        result: &Type,
    ) -> CallResult {
        let carriers = loans::result_carriers(self.program, self.generics, result);
        let mut deps = Vec::new();
        if let CallTarget::Callable {
            callee, signature, ..
        } = target
        {
            for source in signature
                .effects
                .from
                .iter()
                .filter(|s| s.param == signature.params.len())
            {
                deps.push(super::Transfer {
                    slot: Operand::Expr(callee.id),
                    component: source.component.clone(),
                    mode: TransferMode::Project(
                        lending::Key {
                            operation: LendingOperation::Invocation,
                            path: lending::key("call", &source.component),
                        },
                        Box::new(Self::mode_for_source(source)),
                    ),
                    place: self.place(callee),
                    window: None,
                    coerced: false,
                });
            }
        }
        let contract = self.result_contract(target);
        if !carriers.is_empty() {
            self.result_transfers(target, args, result, contract.sources, &mut deps);
        }
        if matches!(
            target,
            CallTarget::Builtin(BuiltinOp::SplitAt | BuiltinOp::Table(TableOp::SplitAt))
        ) && let Some(source) = deps.first()
        {
            let at = args
                .iter()
                .find(|a| a.parameter == 1)
                .and_then(|a| self.const_int(&a.value));
            return CallResult::Split(source.slot, at);
        }
        deps.extend(self.publications(args, &contract.bounds, false));
        CallResult::Transfer(deps, carriers)
    }
    pub(crate) fn release(
        &self,
        accessor: FnId,
        receiver: &CheckedArgument,
        binding: LocalId,
    ) -> Option<Write> {
        let map = matches!(receiver.value.ty, Type::Map { .. })
            && receiver
                .value
                .ty
                .may_carry_view(self.program, self.generics);
        let contract = self.program.functions[accessor.0]
            .accessor
            .as_ref()
            .unwrap();
        let destination = self
            .place(&receiver.value)
            .filter(|_| contract.publish_receiver || map);
        destination
            .filter(|_| receiver.acquisition == Acquisition::Mut)
            .and_then(|place| {
                self.writeback_plan(
                    place,
                    &receiver.value,
                    &regions::receiver_accesses(
                        &self.program.functions[accessor.0].params[0].regions,
                        receiver.value.span,
                    ),
                    vec![super::Transfer {
                        slot: Operand::Local(binding),
                        component: vec![],
                        mode: if contract.publish_receiver {
                            TransferMode::ReplacedValue(binding)
                        } else {
                            TransferMode::WholeValue
                        },
                        place: None,
                        window: None,
                        coerced: false,
                    }],
                    false,
                )
                .and_then(|write| if map { write.map_field(1) } else { Some(write) })
            })
    }
    pub(crate) fn capture_requirements(&self, capture: &Capture) -> Vec<Required> {
        let mut required = vec![];
        let argument = Operand::Expr(capture.value.id);
        for bound in &capture.requirements {
            required.push(Required {
                argument,
                allowed: vec![Transfer {
                    slot: argument,
                    component: vec![],
                    mode: TransferMode::WholeValue,
                    place: self.place(&capture.value),
                    window: Some((None, None)),
                    coerced: false,
                }],
                bound: bound.clone(),
                span: capture.value.span,
                projection: false,
            });
        }
        required
    }
    pub(crate) fn visit(
        &self,
        capture: &Capture,
        captures: &[Capture],
    ) -> (LocalId, Vec<Transfer>) {
        let sources = capture
            .exit_sources
            .as_deref()
            .expect("visitor exit slot")
            .iter()
            .map(|source| {
                let (slot, place) = self.visit_input(source.param, captures);
                Transfer {
                    slot,
                    component: source.component.clone(),
                    mode: source.mode.clone(),
                    place,
                    window: Some((None, None)),
                    coerced: false,
                }
            })
            .collect();
        // This fresh slot starts as None. Its only possible payload is
        // the visitor result, so a general may-writeback would lose
        // precision by mixing the sources of unrelated tuple fields.
        let place = self.place(&capture.value).unwrap();
        debug_assert!(place.path.is_empty());
        (place.root, sources)
    }
    pub(crate) fn spawn(
        &self,
        registrar_local: LocalId,
        span: Span,
        result: &Type,
        direct: FnId,
        local: bool,
        task_inputs: Option<&TaskInputs>,
    ) -> SpawnPlan {
        let external_backing = (!local).then(|| {
            let mut allowed = BTreeSet::from([registrar_local]);
            if let Some(inputs) = task_inputs
                && inputs.registrar == Some(registrar_local)
            {
                allowed.extend(inputs.borrowed.iter().copied());
            }
            allowed
        });
        SpawnPlan {
            result_paths: carrier_paths(self.program, self.generics, result),
            returned: self.program.functions[direct.0]
                .from_sources
                .iter()
                .map(|s| s.param)
                .collect(),
            external_backing,
            span,
        }
    }
    pub(crate) fn projects_owned_storage(&self, place: &CheckedPlace) -> bool {
        self.projection_bases(place).any(|(part, ty)| {
            matches!(ty, Type::ArenaVal(_)) || matches!(part, Projection::BoxPayload)
        })
    }

    pub(crate) fn deref_projections(&self, place: &CheckedPlace) -> Vec<usize> {
        // A provenance loan carried by an aggregate is not an indirection.
        // Only typed span indices and table-view columns dereference backing.
        self.projection_bases(place)
            .enumerate()
            .filter_map(|(i, (part, ty))| {
                matches!(
                    (part, ty),
                    (Projection::Index(_), Type::Span(_) | Type::MutSpan(_))
                        | (
                            Projection::Column(..),
                            Type::Table(TableKind::Shared | TableKind::Exclusive, _)
                        )
                )
                .then_some(i)
            })
            .collect()
    }

    pub(crate) fn projection_bases<'a>(
        &'a self,
        place: &'a CheckedPlace,
    ) -> impl Iterator<Item = (&'a Projection, Type)> {
        place
            .projections
            .iter()
            .scan(self.locals[place.root.0].ty.clone(), |ty, part| {
                let base = ty.normalize(self.program, self.generics);
                *ty = match part {
                    Projection::BoxPayload => match &base {
                        Type::Box(elem) => (**elem).clone(),
                        _ => unreachable!("checked Box projection"),
                    },
                    Projection::Field(i) => base.project_field(self.program, self.generics, *i),
                    Projection::Index(_) => base.element().cloned().unwrap_or(Type::Void),
                    Projection::Column(_, col) => col.clone(),
                };
                Some((part, base))
            })
    }
}
