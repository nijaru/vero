use super::closure::is_scoped_callable;
use super::*;

// An unresolved callback interface is context, not a type in the caller's
// environment. Only a resolved Box constructor can pass it to its payload.
#[derive(Clone, Copy)]
pub(super) enum CallHint<'a> {
    Exact(Option<&'a Type>),
    Success(&'a Type),
    Boxed(&'a CallableSignature, &'a [Option<Type>]),
    Closure(&'a CallableSignature, &'a [Option<Type>]),
}

impl<'a> CallHint<'a> {
    fn argument(param: &'a CheckedParam, ty: Option<&'a Type>, solved: &'a [Option<Type>]) -> Self {
        if ty.is_none()
            && param.intent.access() != ParamIntent::Mut
            && let Some(sig) = param.ty.boxed_callable()
        {
            return Self::Boxed(sig, solved);
        }
        Self::Exact(ty)
    }

    pub(super) fn exact(self) -> Option<&'a Type> {
        match self {
            Self::Exact(ty) => ty,
            _ => None,
        }
    }
}

// Intrinsics have no CheckedFunction header. Resolve their fixed labels before
// checking operands, using the same positional slots as map_arguments.
pub(super) fn intrinsic_indices(args: &[ast::Argument], labels: &[&str]) -> Result<Vec<usize>> {
    let mut indices = Vec::with_capacity(args.len());
    for (position, arg) in args.iter().enumerate() {
        let index = match &arg.name {
            None => position,
            Some(name) => labels
                .iter()
                .position(|label| label == name)
                .ok_or_else(|| {
                    invalid(arg.value.span, format!("unknown parameter label {name}"))
                })?,
        };
        if index < labels.len()
            && let Some(first) = indices.iter().position(|&i| i == index)
        {
            return Err(with_related(
                invalid(arg.value.span, "parameter supplied twice"),
                args[first].value.span,
                "argument first supplied here".into(),
            ));
        }
        indices.push(index);
    }
    Ok(indices)
}

pub(super) fn intrinsic_args<'a>(
    args: &'a [ast::Argument],
    labels: &[&str],
) -> Result<Vec<&'a ast::Expr>> {
    debug_assert!(labels.len() <= 1);
    if args.iter().any(|arg| arg.name.is_some()) {
        intrinsic_indices(args, labels)?;
    }
    Ok(args.iter().map(|arg| &arg.value).collect())
}

// Some operations infer operand types from a particular parameter (such as
// the fallback in masked_load). Check by slot, then restore written order
// before ownership analysis, retaining each argument's parameter number.
fn intrinsic_call(
    args: &[ast::Argument],
    labels: &[&str],
    offset: usize,
    check: impl FnOnce(&[&ast::Expr]) -> Result<(Type, C)>,
) -> Result<(Type, C)> {
    let indices = intrinsic_indices(args, labels)?;
    let mut ordered: Vec<_> = args.iter().map(|a| &a.value).collect();
    if args.len() != labels.len() || indices.iter().copied().eq(0..args.len()) {
        return check(&ordered);
    }
    for (arg, &index) in args.iter().zip(&indices) {
        ordered[index] = &arg.value;
    }
    let (ty, mut kind) = check(&ordered)?;
    let C::Call(_, checked) = &mut kind else {
        unreachable!()
    };
    checked[offset..].sort_by_key(|arg| {
        indices
            .iter()
            .position(|&i| i + offset == arg.parameter)
            .unwrap()
    });
    Ok((ty, kind))
}

enum ArgumentType {
    Known(Type),
    // An unsuffixed number or a row made entirely of such numbers.
    Contextual,
    Unknown,
}

impl Body<'_, '_> {
    // Extraction constrains only the success payload. Erase a box
    // after extraction, never the concrete owner inside its wrapper.
    pub(super) fn infer_call_result(
        &self,
        template: &Type,
        context: CallHint<'_>,
        solved: &mut [Option<Type>],
    ) {
        match (context, template) {
            (CallHint::Success(ty), Type::Result { ok, .. } | Type::Option(ok))
                if !ty.is_erased_box() && *ty != Type::Void =>
            {
                self.unify_pattern(ok, &self.normalize(ty), solved);
            }
            (CallHint::Exact(Some(ty)), _) => {
                self.unify_pattern(template, &self.normalize(ty), solved);
            }
            _ => {}
        }
    }

    pub(super) fn call(
        &mut self,
        callee: &ast::Expr,
        args: &[ast::Argument],
        context: CallHint<'_>,
        span: Span,
        projection: Option<ProjectionUse<'_>>,
        exclusive: bool,
    ) -> Result<CheckedExpr> {
        let expected = context.exact();
        if matches!(&callee.kind, E::Name(name) if self.find_local(name).is_some())
            || matches!(
                callee.kind,
                E::Group(_)
                    | E::Closure { .. }
                    | E::Call(..)
                    | E::Index(..)
                    | E::Propagate(_)
                    | E::Block(_)
                    | E::Unsafe(_)
            )
        {
            let callee = self.expr(callee, None)?;
            return self.invoke(callee, args, expected, span);
        }
        // The selected declaration supplies the kind of each argument. Do not
        // resolve a method's written arguments before checking its receiver.
        let (inner_callee, written_args) = match &callee.kind {
            E::Specialize(inner, raw_args) => (inner.as_ref(), Some(raw_args.clone())),
            _ => (callee, None),
        };
        let written = written_args.as_deref();
        // Intrinsics without generic binders only need to know whether a
        // bracket list was written, so they can diagnose its presence.
        let explicit_presence = written.map(|_| &[][..]);

        let binding = self.lookup(inner_callee)?;
        let declaration = match &binding {
            Some(Binding::Declaration(id)) => Some(self.checker.declarations[id]),
            Some(Binding::Standard(path)) => self.checker.resolve_standard(path).filter(|decl| {
                matches!(
                    decl,
                    Declaration::Function(_) | Declaration::Math(_) | Declaration::Report
                )
            }),
            _ => None,
        }
        .or_else(|| {
            // A module qualifier does not occupy the callable namespace.
            if let E::Name(name) = &inner_callee.kind
                && self.find_local(name).is_none()
                && (binding.is_none()
                    || matches!(&binding, Some(Binding::Standard(path)) if path.len() == 1))
            {
                self.checker
                    .resolve_prelude(name)
                    .filter(|d| matches!(d, Declaration::Function(_)))
            } else {
                None
            }
        });
        let positional = || {
            args.iter()
                .map(|arg| {
                    if arg.name.is_some() {
                        Err(invalid(arg.value.span, "expected a positional argument"))
                    } else {
                        Ok(&arg.value)
                    }
                })
                .collect::<Result<Vec<_>>>()
        };
        let (ty, kind) = match declaration {
            Some(Declaration::Report) => {
                if written.is_some() {
                    return Err(invalid(
                        span,
                        "output operations infer their argument types",
                    ));
                }
                self.report_arguments(args, span)?
            }
            Some(Declaration::Math(op)) => {
                self.math_call(op, None, args, written.is_some(), expected, span)?
            }
            Some(decl) => {
                let explicit_fn_args = written
                    .map(|written| self.written_generic_args(decl, written, span))
                    .transpose()?
                    .flatten();
                ffi::reject_void_argument(explicit_fn_args.as_deref(), span)?;
                let Declaration::Function(id) = decl else {
                    return Err(invalid(callee.span, "declaration is not a function"));
                };
                if self.checker.is_constant_context()
                    && !self.program().const_functions.contains(&id)
                {
                    return Err(invalid(
                        span,
                        "constant evaluation requires a const fn call",
                    ));
                }
                self.checker.prepare_const_fn(id)?;
                self.function_call_with_impl_subst(
                    id,
                    vec![None; self.program().functions[id.0].impl_generic_count],
                    None,
                    explicit_fn_args.as_deref(),
                    args,
                    context,
                    span,
                )?
            }
            _ => {
                match &inner_callee.kind {
                    E::Field(base, name) => {
                        if let Some((decl, head_type_args)) = self.type_head_expr(base)? {
                            let (decl, head_type_args) = if name == "of"
                                && matches!(decl, Declaration::Text(TextType::Bytes))
                            {
                                if head_type_args.is_some() {
                                    return Err(invalid(
                                        span,
                                        "Bytes does not take type arguments",
                                    ));
                                }
                                (Declaration::List, Some(vec![Type::U8]))
                            } else {
                                (decl, head_type_args)
                            };
                            match decl {
                                decl if name == "of"
                                    && (matches!(decl, Declaration::List | Declaration::Map)
                                        || matches!(decl, Declaration::Struct(id) if id == self.program().builtins.set_struct)) =>
                                {
                                    if written.is_some() {
                                        return Err(invalid(
                                            span,
                                            "type arguments belong on the collection type",
                                        ));
                                    }
                                    self.collection_of(
                                        decl,
                                        head_type_args,
                                        &positional()?,
                                        match context {
                                            CallHint::Success(ty) => Some(ty),
                                            CallHint::Exact(Some(Type::Result { ok, .. })) => {
                                                Some(ok)
                                            }
                                            _ => None,
                                        },
                                        span,
                                    )?
                                }
                                Declaration::Index | Declaration::Simd | Declaration::Mask => {
                                    if written.is_some() {
                                        return Err(invalid(
                                            span,
                                            "type arguments belong on the SIMD or Index type",
                                        ));
                                    }
                                    let labels: &[&str] = match (decl, name.as_str()) {
                                        (Declaration::Index, _) => &["i"],
                                        (Declaration::Mask, "from") => &["lanes"],
                                        (Declaration::Mask, "prefix") => &["count"],
                                        (_, "splat") => &["value"],
                                        (_, "from") => &["lanes"],
                                        (_, "load") => &["src", "base"],
                                        (_, "load_or" | "load_partial") => &["src", "base", "fill"],
                                        (_, "masked_load") => &["src", "base", "mask", "fallback"],
                                        _ => &[],
                                    };
                                    let hint = match (decl, name.as_str(), context) {
                                        (Declaration::Index, "new", CallHint::Success(ty)) => {
                                            Some(ty)
                                        }
                                        _ => expected,
                                    };
                                    intrinsic_call(args, labels, 0, |ordered| {
                                        self.simd_associated(
                                            decl,
                                            head_type_args,
                                            name,
                                            ordered,
                                            hint,
                                            span,
                                        )
                                    })?
                                }
                                Declaration::Mut => {
                                    if written.is_some() {
                                        return Err(invalid(
                                            span,
                                            "type arguments belong on Mut[T]",
                                        ));
                                    }
                                    if name != "from" {
                                        return Err(invalid(
                                            span,
                                            "Mut has no such associated function",
                                        ));
                                    }
                                    let target = head_type_args
                                        .as_deref()
                                        .and_then(|ts| ts.first())
                                        .cloned()
                                        .or_else(|| match expected.map(|t| self.normalize(t)) {
                                            Some(Type::Mut(elem)) => Some(*elem),
                                            _ => None,
                                        });
                                    let args = intrinsic_args(args, &["value"])?;
                                    let [arg] = args.as_slice() else {
                                        return Err(invalid(span, "Mut.from requires one operand"));
                                    };
                                    let arg =
                                        self.argument(arg, 0, ParamIntent::Mut, target.as_ref())?;
                                    let elem = self.normalize(&arg.value.ty);
                                    (
                                        Type::Mut(Box::new(elem)),
                                        C::Call(CallTarget::Builtin(BuiltinOp::MutView), vec![arg]),
                                    )
                                }
                                Declaration::Trait(trait_id) => {
                                    // Qualified trait method call: `Trait.method(x, ...)`
                                    self.qualified_trait_call(
                                        trait_id,
                                        head_type_args,
                                        name,
                                        written,
                                        args,
                                        context,
                                        span,
                                    )?
                                }
                                Declaration::Table(kind) if kind != TableKind::Owned => {
                                    return Err(invalid(
                                        span,
                                        format!("{} has no such associated function", kind.name()),
                                    ));
                                }
                                Declaration::RawPtr(_) | Declaration::CInteger(_) => {
                                    let explicit = self.raw_call_generics(
                                        written,
                                        ffi::is_cast(inner_callee),
                                        span,
                                    )?;
                                    self.ffi_associated(
                                        decl,
                                        head_type_args,
                                        name,
                                        explicit.as_deref(),
                                        args,
                                        expected,
                                        span,
                                    )?
                                }
                                Declaration::Struct(_)
                                | Declaration::Enum(_)
                                | Declaration::Map
                                | Declaration::List
                                | Declaration::Deque
                                | Declaration::Table(_)
                                | Declaration::Box
                                | Declaration::Arena
                                | Declaration::ArenaVal
                                | Declaration::File
                                | Declaration::Text(_)
                                | Declaration::Pool(_)
                                | Declaration::Sync(_) => {
                                    // Tensor.from_span[T] names the constructor's element
                                    // binder; Tensor[T].from_span names the same binder.
                                    let (head_type_args, written) = if matches!(decl, Declaration::Struct(id) if id == self.program().builtins.compute.tensor)
                                        && name == "from_span"
                                        && head_type_args.is_none()
                                        && let Some(written) = written
                                    {
                                        (self.written_generic_args(decl, written, span)?, None)
                                    } else {
                                        (head_type_args, written)
                                    };
                                    // Associated inherent function or enum variant constructor
                                    if let Some((fn_id, impl_subst)) = self.find_inherent_assoc(
                                        decl,
                                        head_type_args.as_deref(),
                                        name,
                                        span,
                                    )? {
                                        let explicit = self.inherent_method_generics(
                                            fn_id,
                                            written,
                                            &impl_subst,
                                            span,
                                        )?;
                                        self.function_call_with_impl_subst(
                                            fn_id,
                                            impl_subst,
                                            None,
                                            explicit.as_deref(),
                                            args,
                                            context,
                                            span,
                                        )?
                                    } else {
                                        if matches!(
                                            decl,
                                            Declaration::Map
                                                | Declaration::List
                                                | Declaration::Deque
                                                | Declaration::Table(_)
                                                | Declaration::Box
                                                | Declaration::Arena
                                                | Declaration::ArenaVal
                                                | Declaration::File
                                                | Declaration::Text(_)
                                                | Declaration::Pool(_)
                                                | Declaration::Sync(_)
                                        ) {
                                            return Err(invalid(
                                                span,
                                                "type has no such associated function",
                                            ));
                                        }
                                        let mut expr = self.construct_variant(
                                            inner_callee,
                                            positional()?,
                                            expected,
                                        )?;
                                        expr.span = span;
                                        return Ok(expr);
                                    }
                                }
                                _ => return Err(invalid(callee.span, "unresolved callable")),
                            }
                        } else if name == "parse"
                            && let Some(target) = self.scalar_head(base)?
                            && (target.integer_bounds().is_some()
                                || matches!(target, Type::F32 | Type::F64))
                        {
                            if written.is_some() {
                                return Err(invalid(
                                    span,
                                    "numeric parsers take no type arguments",
                                ));
                            }
                            self.parse_number(target, args, span)?
                        } else if name == "from_bits"
                            && let Some(target) = self.scalar_head(base)?
                            && (target.integer_bounds().is_some()
                                || matches!(target, Type::F32 | Type::F64))
                        {
                            if written.is_some() {
                                return Err(invalid(span, "from_bits takes no type arguments"));
                            }
                            if !matches!(target, Type::F32 | Type::F64) {
                                return Err(invalid(span, "from_bits targets f32 and f64"));
                            }
                            let args = intrinsic_args(args, &["bits"])?;
                            self.float_from_bits(target, &args, span)?
                        } else if let E::Name(target) = &base.kind
                            && self.lookup(base)?.is_none()
                            && self.find_local(target).is_none()
                            && let Some(param) = self
                                .env
                                .generics
                                .params
                                .iter()
                                .position(|p| p.name == *target && p.const_ty.is_none())
                        {
                            // Static trait call on a generic type parameter: `T.name(...)`
                            // resolves associated functions through the declared bounds.
                            self.static_param_trait_call(
                                param, target, name, written, args, context, span,
                            )?
                        } else if matches!(
                            &binding,
                            Some(Binding::Standard(path))
                                if self.checker.resolve_standard(path).is_none()
                        ) && matches!(
                            self.lookup(base)?,
                            Some(Binding::Standard(base_path))
                                if self.checker.resolve_standard(&base_path).is_none()
                        ) {
                            return Err(invalid(callee.span, "unresolved callable"));
                        } else {
                            let base = if name == "or_trap" {
                                self.result_operand(base, context)?
                            } else {
                                self.expr(base, None)?
                            };
                            let base = self.forward_text_method(base, name);
                            let recv_ty = self.normalize(&base.ty);
                            if name == "or_trap"
                                && matches!(recv_ty, Type::Result { .. } | Type::Option(_))
                            {
                                if written.is_some() {
                                    return Err(invalid(span, "or_trap takes no type arguments"));
                                }
                                if !args.is_empty() {
                                    return Err(invalid(span, "or_trap takes no arguments"));
                                }
                                return self.or_trap_value(base, expected, span);
                            }
                            if matches!(recv_ty, Type::Dyn(_)) || erased_box(&recv_ty).is_some() {
                                let (ty, kind) =
                                    self.dyn_method(base, name, explicit_presence, args, span)?;
                                self.note_callee(inner_callee, &kind);
                                return self.finish_expr(span, ty, kind, expected);
                            }
                            let mut missing_bound = None;
                            let mut inherent =
                                self.inherent(&recv_ty, name, span, &mut missing_bound, exclusive)?;
                            let (base, recv_ty) = if let Type::Box(elem) = &recv_ty
                                && !recv_ty.is_erased_box()
                                && inherent.is_none()
                                && !self.has_box_trait_method(&base.ty, name, span)
                            {
                                inherent =
                                    self.inherent(elem, name, span, &mut missing_bound, exclusive)?;
                                (self.box_payload(base)?, (**elem).clone())
                            } else {
                                (base, recv_ty)
                            };
                            if matches!(recv_ty, Type::Scope | Type::TaskHandle(_)) {
                                self.scope_method(
                                    base,
                                    recv_ty,
                                    name,
                                    explicit_presence,
                                    args,
                                    span,
                                )?
                            } else if let Some(res) =
                                self.gpu_method(&base, name, written, args, span)?
                            {
                                res
                            } else if let Some((id, impl_subst)) = inherent {
                                let field = matches!(
                                    self.field(&recv_ty, name, span),
                                    Ok((_, Type::FnPointer(_)))
                                );
                                self.check_dot_collision(&recv_ty, name, Some(id), field, span)?;
                                let explicit_fn_args =
                                    self.inherent_method_generics(id, written, &impl_subst, span)?;
                                if let Some(projection) = projection
                                    && self.program().functions[id.0].accessor.is_some()
                                {
                                    let (_, type_args, args) = self.function_arguments(
                                        id,
                                        impl_subst,
                                        Some(base),
                                        explicit_fn_args.as_deref(),
                                        args,
                                        CallHint::Exact(None),
                                        span,
                                    )?;
                                    let (ty, kind) = self
                                        .projection_call(id, type_args, args, span, projection)?;
                                    self.note_callee(inner_callee, &kind);
                                    return Ok(self.node(span, ty, kind));
                                }
                                self.function_call_with_impl_subst(
                                    id,
                                    impl_subst,
                                    Some(base),
                                    explicit_fn_args.as_deref(),
                                    args,
                                    context,
                                    span,
                                )?
                            } else if let Some(res) = self.table_method(
                                &base,
                                name,
                                explicit_presence,
                                args,
                                span,
                                exclusive,
                            )? {
                                res
                            } else if let Some(res) = self.raw_method_with_generics(
                                &base, name, written, args, expected, span,
                            )? {
                                res
                            } else if let Ok((index, ty)) = self.field(&base.ty, name, span)
                                && self.callable_signature(&ty).is_some()
                            {
                                self.check_dot_collision(&recv_ty, name, None, true, span)?;
                                let callee =
                                    self.project(base, Projection::Field(index), ty, span, None)?;
                                return self.invoke(callee, args, expected, span);
                            } else if let Some(op) = IntegerOp::method(name)
                                && (recv_ty.integer_layout().is_some()
                                    || matches!(recv_ty, Type::Simd(..)))
                            {
                                self.integer_method(
                                    base,
                                    recv_ty,
                                    op,
                                    written.is_some(),
                                    &intrinsic_args(
                                        args,
                                        match op {
                                            IntegerOp::WrappingShl | IntegerOp::WrappingShr => {
                                                &["count"]
                                            }
                                            IntegerOp::CountOnes => &[],
                                            _ => &["other"],
                                        },
                                    )?,
                                    span,
                                )?
                            } else if self.has_simd_method(&recv_ty, name) {
                                let labels: &[&str] = match name.as_str() {
                                    "select" => &["if_true", "if_false"],
                                    "extract" if matches!(recv_ty, Type::Mask(_) | Type::Bool) => {
                                        &["index"]
                                    }
                                    "extract" => &["lane"],
                                    "replace" => &["lane", "value"],
                                    "store" => &["dst", "base"],
                                    "masked_store" => &["dst", "base", "mask"],
                                    _ => &[],
                                };
                                intrinsic_call(args, labels, 1, |ordered| {
                                    self.simd_method(&base, name, written, ordered, expected, span)
                                })?
                            } else if let Some(op) =
                                MathOp::named(name).filter(|op| op.supports(&recv_ty))
                            {
                                self.math_call(
                                    op,
                                    Some(base),
                                    args,
                                    written.is_some(),
                                    expected,
                                    span,
                                )?
                            } else if let Some(res) = self
                                .try_builtin_method(&base, name, written, args, span, exclusive)?
                            {
                                res
                            } else {
                                self.dot_trait_method(
                                    base,
                                    missing_bound,
                                    name,
                                    written,
                                    args,
                                    context,
                                    span,
                                )?
                            }
                        }
                    }
                    E::Name(name) if binding.is_none() && name == "print" => {
                        self.print_arguments(args, span)?
                    }
                    E::Name(name)
                        if (binding.is_none() && self.find_local(name).is_none()
                            || matches!(&binding, Some(Binding::Standard(path)) if path.first().is_some_and(|m| m != "math")))
                            && matches!(
                                name.as_str(),
                                "trap" | "assert" | "drop" | "min" | "max"
                            ) =>
                    {
                        let labels: &[&str] = match name.as_str() {
                            "trap" => &[],
                            "assert" => &["cond"],
                            "drop" => &["value"],
                            _ => &["x", "y"],
                        };
                        intrinsic_call(args, labels, 0, |ordered| {
                            self.builtin(name, ordered, expected, span)
                        })?
                    }
                    E::Case(_) => {
                        let mut expr =
                            self.construct_variant(inner_callee, positional()?, expected)?;
                        expr.span = span;
                        return Ok(expr);
                    }
                    E::Name(name)
                        if binding.is_none()
                            && matches!(name.as_str(), "Some" | "None" | "Ok" | "Err") =>
                    {
                        let mut expr =
                            self.construct_variant(inner_callee, positional()?, expected)?;
                        expr.span = span;
                        return Ok(expr);
                    }
                    _ => return Err(invalid(callee.span, "unresolved callable")),
                }
            }
        };
        if let C::Call(CallTarget::Function(..) | CallTarget::TraitMethod { .. }, args) = &kind {
            self.checker.check_view_storage(&ty, &self.env, span)?;
            for arg in args {
                self.checker
                    .check_view_storage(&arg.value.ty, &self.env, arg.value.span)?;
            }
        }
        self.note_callee(inner_callee, &kind);
        self.finish_expr(span, ty, kind, expected)
    }

    pub(super) fn record_pack_use(&mut self, expr: &CheckedExpr) -> Result<()> {
        expr.require_storage()?;
        let Some(place) = expr.place().filter(|place| {
            place.projections.is_empty()
                && matches!(
                    self.program()
                        .parameter_binder(self.locals[place.root.0].span),
                    Some(ParameterBinder::Pack { .. })
                )
        }) else {
            return Err(invalid(expr.span, "expected a pack parameter"));
        };
        if self.outer_count.is_some_and(|n| place.root.0 < n) {
            return Err(unsupported(
                expr.span,
                "capturing a whole pack; capture a visited element instead",
            ));
        }
        self.checker.checked.pack_uses.insert(expr.id);
        Ok(())
    }

    fn note_callee(&self, callee: &ast::Expr, kind: &C) {
        let span = match &callee.kind {
            E::Field(_, name) => Span {
                start: callee.span.end - name.len() as u32,
                ..callee.span
            },
            _ => callee.span,
        };
        match kind {
            C::Call(call, _) => self.checker.note_call(span, call),
            C::WithProjection { accessor, .. } => self
                .checker
                .note_call(span, &CallTarget::Function(*accessor, vec![])),
            _ => {}
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn function_call_with_impl_subst(
        &mut self,
        id: FnId,
        impl_bindings: Vec<Option<Type>>,
        receiver: Option<CheckedExpr>,
        explicit_type_args: Option<&[Type]>,
        args: &[ast::Argument],
        context: CallHint<'_>,
        span: Span,
    ) -> Result<(Type, C)> {
        if self.checker.reporting_entry == Some(id) {
            return Err(invalid(
                span,
                "an untyped entry point cannot be called as a helper",
            ));
        }
        if self.program().gpu.kernels.contains_key(&id) {
            return Err(invalid(
                span,
                "GPU kernels must be invoked through Device.submit",
            ));
        }
        self.require_callable_unsafe(self.program().functions[id.0].boundary.abi(), span)?;
        if let Some(accessor) = &self.program().functions[id.0].accessor {
            return Err(invalid(
                span,
                if accessor.always {
                    "an always accessor must be invoked by with"
                } else {
                    "an accessor must be invoked by a yielding if let"
                },
            ));
        }
        let (ret, type_args, args) = self.function_arguments(
            id,
            impl_bindings,
            receiver,
            explicit_type_args,
            args,
            context,
            span,
        )?;
        self.checker
            .check_compute_call(id, &type_args, &args, &self.env.generics)?;
        if let Some(op) = super::super::check::gpu_decl::intrinsic(&self.program().functions[id.0])
        {
            return Ok((ret, C::Call(CallTarget::Builtin(BuiltinOp::Gpu(op)), args)));
        }
        Ok((ret, C::Call(CallTarget::Function(id, type_args), args)))
    }

    #[allow(clippy::too_many_arguments)]
    fn function_arguments(
        &mut self,
        id: FnId,
        impl_bindings: Vec<Option<Type>>,
        receiver: Option<CheckedExpr>,
        explicit_type_args: Option<&[Type]>,
        args: &[ast::Argument],
        context: CallHint<'_>,
        span: Span,
    ) -> Result<(Type, Vec<Type>, Vec<CheckedArgument>)> {
        let f = self.program().functions[id.0].clone();
        self.arguments_against(
            id,
            f,
            impl_bindings,
            receiver,
            explicit_type_args,
            args,
            context,
            span,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn arguments_against(
        &mut self,
        id: FnId,
        f: CheckedFunction,
        impl_bindings: Vec<Option<Type>>,
        receiver: Option<CheckedExpr>,
        explicit_type_args: Option<&[Type]>,
        args: &[ast::Argument],
        context: CallHint<'_>,
        span: Span,
    ) -> Result<(Type, Vec<Type>, Vec<CheckedArgument>)> {
        let pack = self.program().pack(&f.params);
        let total_generics = f.generics.params.len();
        let mut solved: Vec<Option<Type>> = vec![None; total_generics];
        for (i, b) in impl_bindings.into_iter().enumerate() {
            if i < total_generics {
                solved[i] = b;
            }
        }
        if let Some(explicit) = explicit_type_args {
            let own_explicit_indices: Vec<usize> = (f.impl_generic_count..total_generics)
                .filter(|&i| {
                    !f.generics.params[i].implicit && pack.is_none_or(|(_, slot)| slot != i)
                })
                .collect();
            if explicit.len() > own_explicit_indices.len() {
                return Err(invalid(
                    span,
                    format!(
                        "{} expects {} explicit type arguments, found {}",
                        f.name,
                        own_explicit_indices.len(),
                        explicit.len()
                    ),
                ));
            }
            for (slot, ty) in own_explicit_indices.into_iter().zip(explicit) {
                solved[slot] = Some(ty.clone());
            }
        }

        let call_ret_template = f.call_type();
        self.infer_call_result(&call_ret_template, context, &mut solved);
        let mut checked = Vec::new();
        if let Some(mut value) = receiver {
            let param = f
                .params
                .first()
                .filter(|p| p.name == "self")
                .ok_or_else(|| invalid(span, "associated function requires a type name"))?;
            let acquisition = match param.intent {
                ParamIntent::Read | ParamIntent::RangeRead => Acquisition::Read,
                ParamIntent::Mut | ParamIntent::RangeMut => {
                    self.writable_expr(&value)?;
                    Acquisition::Mut
                }
                ParamIntent::Take if self.is_copy(&value.ty) => Acquisition::Copy,
                ParamIntent::Take => {
                    value = self.consume_receiver(value)?;
                    Acquisition::Move
                }
            };
            let norm = self.normalize(&value.ty);
            self.unify_pattern(&param.ty, &norm, &mut solved);
            checked.push(CheckedArgument {
                parameter: 0,
                acquisition,
                value,
            });
        }
        let offset = checked.len();
        let atomic = super::super::sync::atomic_method(&f);
        if pack.is_none() && f.params.len() < args.len() + offset {
            return Err(with_related(
                invalid(span, "incorrect number of arguments"),
                f.span,
                format!("function '{}' is declared here", f.name),
            ));
        }
        let (indices, used) = self.map_arguments(
            &f.params,
            offset,
            args,
            &mut solved,
            Some((f.span, f.name.as_str())),
        )?;
        let mut pending = None;
        for (arg, index) in args.iter().zip(indices) {
            self.complete_cursor_bounds(&f.generics, &mut solved, &mut pending);
            let p = &f.params[index];
            if pack.is_some_and(|(param, _)| index == param) {
                let spread = match &arg.value.kind {
                    E::Spread(inner) => Some(inner.as_ref()),
                    _ => None,
                };
                let value =
                    self.argument(spread.unwrap_or(&arg.value), index, ParamIntent::Read, None)?;
                if spread.is_some() {
                    self.record_pack_use(&value.value)?;
                }
                checked.push(value);
                continue;
            }
            if matches!(p.ty, Type::Callable(_)) {
                let callback = self.trait_argument(p, &arg.value, &mut solved)?;
                if let Some(ParameterBinder::Owned { slot, .. }) =
                    self.program().parameter_binder(p.span)
                {
                    solved[slot] = Some(callback.value.ty.clone());
                }
                checked.push(callback);
                continue;
            }
            let mut hint = self.argument_hint(p, &solved, arg.value.span)?;
            // The box stores the concrete environment, not its interface.
            // Only the closure literal gets the interface as a typing hint.
            let boxed_literal = hint.is_none()
                && f.is_builtin
                && matches!(f.inherent_on, Some(Type::Box(_)))
                && matches!(argument_intent(&arg.value).0.kind, E::Closure { .. });
            if boxed_literal
                && let CallHint::Success(ty) = context
                && let Some(sig) = ty.boxed_callable()
            {
                hint = Some(Type::Callable(Box::new(sig.clone())));
            }
            if hint.is_none()
                && let Type::Array { elem, .. } = &p.ty
                && let E::Array(items) = &argument_intent(&arg.value).0.kind
                && let Some(elem) =
                    partial_subst_and_norm(self.program(), &self.env.generics, elem, &solved)
            {
                hint = Some(Type::Array {
                    elem: Box::new(elem),
                    len: Box::new(Type::const_integer(items.len() as i128)),
                });
            }
            if hint.is_none()
                && let Type::Simd(elem, _) = &p.ty
                && super::expr::untyped_number(argument_intent(&arg.value).0)
                && let Some(elem) =
                    partial_subst_and_norm(self.program(), &self.env.generics, elem, &solved)
            {
                hint = Some(elem);
            }
            let arg_hint = match context {
                CallHint::Boxed(sig, outer) if boxed_literal => CallHint::Closure(sig, outer),
                _ => CallHint::argument(p, hint.as_ref(), &solved),
            };
            let required = if let Type::Param(i) = p.ty {
                f.generics.params.get(i).and_then(|g| g.callable.as_ref())
            } else {
                None
            };
            if required.is_some()
                && self
                    .known_operand_type(argument_intent(&arg.value).0)
                    .as_ref()
                    .is_some_and(is_scoped_callable)
            {
                return Err(Diagnostic::invalid("V1005","owned callable parameter requires an owned closure or plain function; a scoped callable cannot escape").at(argument_intent(&arg.value).0.span));
            }
            let checked_arg = self.argument_with_hint(
                &arg.value,
                index,
                p.intent,
                arg_hint,
                Some((p.span, p.name.as_str())),
            )?;
            let mut checked_arg = self.infer_argument(p, checked_arg, &mut solved)?;
            // A [T] parameter can infer T from the actual element type.
            if hint.is_none()
                && p.intent.borrows_range()
                && let Some(sub_p) =
                    partial_subst_and_norm(self.program(), &self.env.generics, &p.ty, &solved)
            {
                match (p.intent.access(), &sub_p, &checked_arg.value.ty) {
                    (
                        ParamIntent::Read,
                        Type::Span(want),
                        Type::Array { elem, .. } | Type::List(elem),
                    ) if elem == want => {
                        checked_arg.acquisition = Acquisition::Span;
                    }
                    (
                        ParamIntent::Mut,
                        Type::MutSpan(want),
                        Type::Array { elem, .. } | Type::List(elem),
                    ) if elem == want => {
                        self.writable_expr(&checked_arg.value)?;
                        checked_arg.acquisition = Acquisition::MutSpan;
                    }
                    _ => {}
                }
            }
            checked.push(checked_arg);
        }
        if let Some(op) = atomic
            && (0..f.params.len()).any(|i| {
                !used.contains(&i) && !super::super::sync::atomic_order_slots(op).contains(&i)
            })
        {
            return Err(invalid(span, "missing required atomic argument"));
        }
        self.complete_cursor_bounds(&f.generics, &mut solved, &mut pending);
        if let Some((param, slot)) = pack {
            // A compile-time list only. A forwarded group still occupies one
            // symbolic position until the enclosing instance is specialized.
            solved[slot] = Some(Type::Tuple(
                checked
                    .iter()
                    .filter(|a| a.parameter == param)
                    .map(|a| a.value.ty.clone())
                    .collect(),
            ));
        }
        // A subscript accepts either an integer or a range. Preserve the
        // integer default only when arguments left the result unconstrained.
        if self.widen_index_at == Some(span)
            && let Type::Param(i) = call_ret_template
        {
            solved[i].get_or_insert(Type::Int);
        }
        let mut type_args = Vec::with_capacity(total_generics);
        for (gp, inferred) in f.generics.params.iter().zip(solved) {
            let raw = inferred
                .or_else(|| gp.default.as_ref().map(|d| d.substitute(&type_args)))
                .ok_or_else(|| {
                    invalid(
                        span,
                        format!(
                            "cannot infer generic argument for {} in call to {}",
                            gp.name, f.name
                        ),
                    )
                })?;
            self.program().validate_const_type(&raw, span)?;
            let ty = self.normalize(&raw);
            if let Some(const_ty) = &gp.const_ty {
                let expected = const_ty
                    .substitute(&type_args)
                    .normalize(self.program(), &self.env.generics);
                if !matches!(&ty, Type::Const(c) if c.ty == expected) {
                    return Err(invalid(
                        span,
                        format!("incorrect const argument type for {}", gp.name),
                    ));
                }
            } else if matches!(ty, Type::Const(_)) {
                return Err(invalid(
                    span,
                    format!("expected a type argument for {}", gp.name),
                ));
            }
            type_args.push(ty);
        }
        if atomic.is_none() {
            for (i, param) in f
                .params
                .iter()
                .enumerate()
                .filter(|(i, _)| !used.contains(i))
            {
                if matches!(param.ty, Type::Callable(_)) {
                    self.checker.prepare_callback_default((id, i))?;
                }
                let default = self
                    .program()
                    .parameter_defaults
                    .get(&id)
                    .and_then(|defaults| defaults.get(i)?.as_ref())
                    .ok_or_else(|| {
                        with_related(
                            invalid(
                                span,
                                if pack.is_some_and(|(index, _)| i > index) {
                                    format!(
                                        "missing required named-only argument {} after pack",
                                        param.name
                                    )
                                } else {
                                    format!("missing required argument {}", param.name)
                                },
                            ),
                            param.span,
                            format!("parameter '{}' is declared here", param.name),
                        )
                    })?;
                let value = match default {
                    ParameterDefault::Callback(shape) => {
                        let ty =
                            self.normalize(&Type::Closure(shape.clone()).substitute(&type_args));
                        self.node(span, ty, C::Closure(vec![]))
                    }
                    ParameterDefault::Absent => {
                        let ty = self.normalize(&param.ty.substitute(&type_args));
                        self.node(span, ty, C::Variant(VariantId::None, vec![]))
                    }
                    ParameterDefault::Scalar(term) | ParameterDefault::Present(term) => {
                        let raw = Type::Const(Box::new(term.clone())).substitute(&type_args);
                        self.program().validate_const_type(&raw, span)?;
                        let Type::Const(term) = self.normalize(&raw) else {
                            unreachable!()
                        };
                        let ty = term.ty.clone();
                        let kind = match term.literal() {
                            Some(value) => C::Literal(value),
                            None => C::ConstValue(term),
                        };
                        let present = matches!(default, ParameterDefault::Present(_));
                        let payload = self.node(span, ty, kind);
                        if present {
                            let ty = Type::Option(Box::new(payload.ty.clone()));
                            self.node(span, ty, C::Variant(VariantId::Some, vec![(0, payload)]))
                        } else {
                            payload
                        }
                    }
                };
                checked.push(CheckedArgument {
                    parameter: i,
                    acquisition: if param.intent.access() == ParamIntent::Read {
                        Acquisition::Read
                    } else {
                        Acquisition::Copy
                    },
                    value,
                });
            }
        }

        self.check_call_bounds(&f, &type_args, pack, &checked, span)?;
        // Re-verify all arguments against substituted & normalized param types.
        for checked_arg in checked.iter().skip(offset) {
            if pack.is_some_and(|(param, _)| param == checked_arg.parameter) {
                continue;
            }
            self.program().validate_const_type(
                &f.params[checked_arg.parameter].ty.substitute(&type_args),
                span,
            )?;
            let want = f.params[checked_arg.parameter].ty.substitute_and_normalize(
                self.program(),
                &self.env.generics,
                &type_args,
            );
            if let Type::Param(i) = f.params[checked_arg.parameter].ty
                && let Some((_, required)) =
                    f.generics.params.get(i).and_then(|gp| gp.callable.as_ref())
            {
                let required = required.map_types(|t| t.substitute(&type_args));
                if !self
                    .callable_signature(&want)
                    .is_some_and(|actual| required.accepts(&actual))
                {
                    return Err(invalid(
                        checked_arg.value.span,
                        "argument does not satisfy callable bound",
                    ));
                }
            }
            self.verify_arg_type(checked_arg, f.params[checked_arg.parameter].intent, &want)?;
        }
        self.program()
            .validate_const_type(&call_ret_template.substitute(&type_args), span)?;
        let ret_ty = call_ret_template.substitute_and_normalize(
            self.program(),
            &self.env.generics,
            &type_args,
        );
        if let Some(op) = atomic {
            self.checker
                .finish_atomic_arguments(op, &type_args[0], &mut checked, span)?;
        }
        Ok((ret_ty, type_args, checked))
    }

    pub(super) fn check_function_bounds(
        &self,
        f: &CheckedFunction,
        type_args: &[Type],
        span: Span,
    ) -> Result<()> {
        if self.program().pack(&f.params).is_some() {
            return Err(invalid(span, "a variadic function requires a direct call"));
        }
        self.check_call_bounds(f, type_args, None, &[], span)
    }

    fn check_call_bounds(
        &self,
        f: &CheckedFunction,
        type_args: &[Type],
        pack: Option<(usize, usize)>,
        args: &[CheckedArgument],
        span: Span,
    ) -> Result<()> {
        for (i, gp) in f.generics.params.iter().enumerate() {
            if let Some((param, slot)) = pack
                && i == slot
            {
                for arg in args.iter().filter(|a| a.parameter == param) {
                    for bound in &gp.bounds {
                        let bound = bound.substitute_and_normalize(
                            self.program(),
                            &self.env.generics,
                            type_args,
                        );
                        if !arg.value.ty.implements_trait(
                            self.program(),
                            &self.env.generics,
                            &bound,
                        ) {
                            return Err(with_related(
                                invalid(
                                    arg.value.span,
                                    format!(
                                        "pack element {} does not implement {}",
                                        arg.value.ty.display_in(self.program(), &self.env.generics),
                                        bound.display_in(self.program(), &self.env.generics)
                                    ),
                                ),
                                f.params[param].span,
                                "required by this pack parameter".into(),
                            ));
                        }
                    }
                }
                continue;
            }
            for bound in &gp.bounds {
                let sub_b =
                    bound.substitute_and_normalize(self.program(), &self.env.generics, type_args);
                if !type_args[i].implements_trait(self.program(), &self.env.generics, &sub_b) {
                    return Err(with_related(
                        invalid(
                            span,
                            format!(
                                "type {} does not implement {}",
                                type_args[i].display_in(self.program(), &self.env.generics),
                                sub_b.display_in(self.program(), &self.env.generics)
                            ),
                        ),
                        f.span,
                        format!("required by bound on '{}'", f.name),
                    ));
                }
            }
        }
        for (pred_ty, bounds) in &f.generics.predicates {
            let sub_ty =
                pred_ty.substitute_and_normalize(self.program(), &self.env.generics, type_args);
            for bound in bounds {
                let sub_b =
                    bound.substitute_and_normalize(self.program(), &self.env.generics, type_args);
                if !sub_ty.implements_trait(self.program(), &self.env.generics, &sub_b) {
                    let mut error = invalid(
                        span,
                        format!(
                            "type {} does not implement {}",
                            sub_ty.display_in(self.program(), &self.env.generics),
                            sub_b.display_in(self.program(), &self.env.generics)
                        ),
                    );
                    if f.is_builtin
                        && f.name == "get"
                        && matches!(f.inherent_on, Some(Type::Map { .. }))
                        && sub_b.trait_id == self.program().builtins.copy_trait
                    {
                        error = error.hint("Map.get copies the value. Use inspect to read it, entry to modify it, or remove to take ownership.");
                    }
                    return Err(with_related(
                        error,
                        f.span,
                        format!("required by bound on '{}'", f.name),
                    ));
                }
            }
        }
        Ok(())
    }

    // Only use types known without checking an operand or choosing a default.
    fn argument_type(&self, source: &ast::Expr) -> Result<ArgumentType> {
        use ArgumentType::*;
        let (operand, _) = argument_intent(source);
        let E::Array(items) = &operand.kind else {
            return Ok(if super::expr::untyped_number(operand) {
                Contextual
            } else {
                self.known_operand_type(operand).map_or(Unknown, Known)
            });
        };
        if items.is_empty() {
            return Ok(Unknown);
        }
        let mut elem = None;
        for item in items {
            let ty = match self.argument_type(item)? {
                Known(ty) => ty,
                Contextual => continue,
                Unknown => return Ok(Unknown),
            };
            // An expected element type can borrow a text owner or erase a
            // box. Leave those choices to the ordinary contextual check.
            if matches!(ty, Type::Text | Type::TextBuilder | Type::Box(_)) {
                return Ok(Unknown);
            }
            if let Some(previous) = &elem {
                if previous != &ty {
                    if is_number(previous) && is_number(&ty) {
                        self.expect(item.span, &ty, Some(previous))?;
                    }
                    return Ok(Unknown);
                }
            } else {
                elem = Some(ty);
            }
        }
        let Some(ty) = elem else {
            return Ok(Contextual);
        };
        Ok(Known(Type::Array {
            elem: Box::new(ty),
            len: Box::new(Type::const_integer(items.len() as i128)),
        }))
    }

    fn known_operand_type(&self, operand: &ast::Expr) -> Option<Type> {
        use crate::syntax::lexer::Literal::*;
        let lit = match &operand.kind {
            E::Name(name) => {
                return self
                    .find_local(name)
                    .map(|id| self.normalize(&self.locals[id.0].ty));
            }
            E::Range { .. } => return Some(Type::Range(Box::new(Type::Int))),
            E::Literal(lit) => lit,
            E::Unary("-", inner)
                if let E::Literal(lit @ (Integer { .. } | Float { .. })) = &inner.kind =>
            {
                lit
            }
            _ => return None,
        };
        match lit {
            Byte(_) => Some(Type::U8),
            Bool(_) => Some(Type::Bool),
            Text(_) => Some(Type::Str),
            Bytes(_) => Some(Type::Span(Box::new(Type::U8))),
            Integer { suffix, .. } | Float { suffix, .. } => suffix.as_deref().and_then(scalar),
        }
    }

    // A later callback can supply a type needed by an earlier one. Use only
    // its declared signature or an already typed value, never its body or
    // captures. The ordinary argument pass still checks the full contract.
    fn callback_constraints(
        &mut self,
        template: &CallableSignature,
        source: &ast::Expr,
        solved: &mut [Option<Type>],
    ) -> Result<()> {
        let (operand, _) = argument_intent(source);
        if let E::Closure {
            parameters, result, ..
        } = &operand.kind
        {
            for ((mode, want), param) in template.params.iter().zip(parameters) {
                if let Some(written) = &param.ty {
                    let mut intent = param
                        .intent
                        .map_or(mode.access(), |i| param_intent(Some(i)));
                    let ty = self
                        .checker
                        .parameter_type(written, &mut self.env, &mut intent)?;
                    self.unify_pattern(want, &self.normalize(&ty), solved);
                }
            }
            if let Some(written) = result {
                let ty = self.ty(written)?;
                self.unify_pattern(&template.result, &self.normalize(&ty), solved);
            }
            return Ok(());
        }
        let actual = if let Some(ty) = self.known_operand_type(operand) {
            self.callable_signature(&ty)
        } else if let Some(Declaration::Function(id)) = self.lookup_decl(operand)? {
            self.checker.prepare_const_header(id)?;
            let f = &self.program().functions[id.0];
            f.generics
                .params
                .is_empty()
                .then(|| super::super::ffi::function_signature(f))
        } else {
            None
        };
        if let Some(actual) = actual {
            self.infer_callback_types(template, &actual, solved);
        }
        Ok(())
    }

    fn infer_callback_types(
        &self,
        template: &CallableSignature,
        actual: &CallableSignature,
        solved: &mut [Option<Type>],
    ) -> bool {
        for ((_, want), (_, ty)) in template.params.iter().zip(&actual.params) {
            if partial_subst(want, solved).is_none() {
                self.unify_pattern(want, &self.normalize(ty), solved);
            }
        }
        partial_subst(&template.result, solved).is_some()
            || self.unify_pattern(&template.result, &self.normalize(&actual.result), solved)
    }

    pub(super) fn map_arguments(
        &mut self,
        params: &[CheckedParam],
        offset: usize,
        args: &[ast::Argument],
        solved: &mut [Option<Type>],
        callee: Option<(Span, &str)>,
    ) -> Result<(Vec<usize>, BTreeSet<usize>)> {
        let pack = self.program().pack(params).map(|(index, _)| index);
        let mut used: BTreeSet<_> = (0..offset).chain(pack).collect();
        let mut first_supplied: BTreeMap<usize, Span> = BTreeMap::new();
        // Resolve labels and collect fixed types before checking expressions.
        let mut indices = Vec::with_capacity(args.len());
        for (position, arg) in args.iter().enumerate() {
            let index = match &arg.name {
                Some(name) => params.iter().position(|p| &p.name == name).ok_or_else(|| {
                    let mut error =
                        invalid(arg.value.span, format!("unknown parameter label {name}"));
                    if let Some((callee_span, callee_name)) = callee {
                        error = with_related(
                            error,
                            callee_span,
                            format!("function '{callee_name}' is declared here"),
                        );
                    }
                    error
                })?,
                None => pack.map_or(position + offset, |p| p.min(position + offset)),
            };
            if pack == Some(index) {
                if arg.name.is_some() {
                    return Err(invalid(arg.value.span, "pack arguments must be positional"));
                }
                indices.push(index);
                continue;
            }
            if matches!(arg.value.kind, E::Spread(_)) {
                return Err(invalid(arg.value.span, "spread requires a pack parameter"));
            }
            if !used.insert(index) {
                let mut error = invalid(arg.value.span, "parameter supplied twice");
                if let Some(&first_span) = first_supplied.get(&index) {
                    error = with_related(error, first_span, "argument first supplied here".into());
                }
                if let Some(param) = params.get(index) {
                    error = with_related(
                        error,
                        param.span,
                        format!("parameter '{}' is declared here", param.name),
                    );
                }
                return Err(error);
            }
            first_supplied.insert(index, arg.value.span);
            indices.push(index);
            let p = &params[index];
            if solved.iter().any(Option::is_none)
                && !matches!(p.ty, Type::Callable(_))
                && let ArgumentType::Known(known) = self.argument_type(&arg.value)?
            {
                if let Some((template, sig)) = self.boxed_callback_constraint(p, &known) {
                    self.infer_callback_types(template, &sig, solved);
                } else {
                    self.unify_pattern(&p.ty, &known, solved);
                }
            }
        }
        for (arg, &index) in args.iter().zip(&indices) {
            if !solved.iter().any(Option::is_none) {
                break;
            }
            if let Type::Callable(template) = &params[index].ty {
                self.callback_constraints(template, &arg.value, solved)?;
            }
        }
        Ok((indices, used))
    }

    // A new source type may expose another bound (Rows: Cursor[Row],
    // Row: Cursor[T]). Slots only fill, so the number of holes both bounds
    // this loop and tells us when the last argument added no evidence.
    pub(super) fn complete_cursor_bounds(
        &self,
        generics: &GenericParams,
        solved: &mut [Option<Type>],
        pending: &mut Option<usize>,
    ) {
        loop {
            let holes = solved.iter().filter(|slot| slot.is_none()).count();
            if holes == 0 || *pending == Some(holes) {
                return;
            }
            *pending = Some(holes);
            self.infer_cursor_bounds(generics, solved);
        }
    }

    // Use only the evidence already available at this argument. Match each
    // witness independently: a partial or failed match must not bind a slot.
    fn infer_cursor_bounds(&self, generics: &GenericParams, solved: &mut [Option<Type>]) {
        let b = self.program().builtins;
        let mut hints = None;
        let mut infer = |source: &Type, bounds: &[TraitRef]| {
            for bound in bounds {
                if bound.trait_id != b.cursor_trait
                    || bound
                        .args
                        .iter()
                        .all(|arg| partial_subst(arg, solved).is_some())
                {
                    continue;
                }
                let mut candidates = self
                    .cursor_witnesses(source, bound.trait_id)
                    .into_iter()
                    .filter_map(|witness| {
                        let mut candidate = solved.to_vec();
                        bound
                            .args
                            .iter()
                            .zip(&witness.args)
                            .all(|(template, actual)| {
                                self.unify_pattern(template, actual, &mut candidate)
                            })
                            .then_some(candidate)
                    });
                if let Some(candidate) = candidates.next()
                    && candidates.next().is_none()
                {
                    let slots = hints.get_or_insert_with(|| solved.to_vec());
                    for (slot, ty) in slots.iter_mut().zip(candidate) {
                        if let Some(ty) = ty {
                            if slot.as_ref().is_some_and(|known| *known != ty) {
                                return false;
                            }
                            *slot = Some(ty);
                        }
                    }
                }
            }
            true
        };
        // Trait method slots follow Self and the enclosing trait parameters.
        let offset = solved.len() - generics.params.len();
        for (param, source) in generics.params.iter().zip(&solved[offset..]) {
            if let Some(source) = source
                && !infer(source, &param.bounds)
            {
                return;
            }
        }
        for (ty, bounds) in &generics.predicates {
            if let Some(source) =
                partial_subst_and_norm(self.program(), &self.env.generics, ty, solved)
                && !infer(&source, bounds)
            {
                return;
            }
        }
        if let Some(mut slots) = hints {
            solved.swap_with_slice(&mut slots);
        }
    }

    pub(super) fn trait_argument(
        &mut self,
        param: &CheckedParam,
        source: &ast::Expr,
        solved: &mut [Option<Type>],
    ) -> Result<CheckedArgument> {
        let (_, written) = argument_intent(source);
        let arg = self.check_trait_argument(param, source, solved)?;
        if matches!(&param.ty, Type::Callable(sig) if sig.owned)
            && (!self
                .callable_signature(&arg.value.ty)
                .is_some_and(|sig| sig.owned)
                || matches!(&arg.value.ty, Type::Opaque(id, _) if self.program().opaques[id.0].dependent))
        {
            return Err(owned_callback_error(source.span));
        }
        // Check escape permission before suggesting a transfer. Taking a
        // scoped loan cannot make its environment independent.
        if arg.acquisition == Acquisition::Move && matches!(param.ty, Type::Callable(_)) {
            self.require_take(&arg.value, written, Some((param.span, &param.name)))?;
        }
        Ok(arg)
    }

    pub(super) fn partial_closure(
        &mut self,
        source: &ast::Expr,
        sig: &CallableSignature,
        solved: &mut [Option<Type>],
    ) -> Result<CheckedExpr> {
        let E::Closure {
            captures,
            mode,
            parameters,
            result,
            body,
        } = &source.kind
        else {
            unreachable!("partial closure hint requires a literal")
        };
        self.closure(
            source.span,
            captures.as_deref(),
            *mode,
            parameters,
            result.as_ref(),
            body,
            None,
            Some(super::closure::ClosureHints::from_signature(
                sig,
                Some(solved),
            )),
            None,
        )
    }

    fn check_trait_argument(
        &mut self,
        param: &CheckedParam,
        source: &ast::Expr,
        solved: &mut [Option<Type>],
    ) -> Result<CheckedArgument> {
        // Check the callback once with the known parts of its signature.
        // Its own parameter and result types can constrain the remaining
        // arguments. The substituted contract is verified at the call.
        let hint = self.argument_hint(param, solved, source.span)?;
        let (inner, intent) = argument_intent(source);
        // A local literal already has its own types and checked MIR. Require
        // the same action proof as for an inline literal, even when the
        // callback's result still has to solve a generic parameter.
        if matches!(&param.ty, Type::Callable(sig) if sig.effects.pure && !sig.owned)
            && let E::Name(name) = &inner.kind
            && let Some(id) = self.find_local(name)
            && let Type::Closure(shape) = &self.locals[id.0].ty
            && shape.is_scoped_literal(self.program())
        {
            self.checker
                .checked
                .action_bounds
                .insert(shape.function, ActionBound::Pure);
        }
        if let Type::Callable(sig) = &param.ty
            && hint.is_none()
            && intent.map_or(param.intent.access() != ParamIntent::Mut, |written| {
                written == param.intent
            })
        {
            let constructor = match &inner.kind {
                E::Case(_) => true,
                E::Field(base, _) => self.enum_head_expr(base)?.is_some(),
                _ => false,
            };
            let value = match &inner.kind {
                E::Closure { .. } => self.partial_closure(inner, sig, solved)?,
                // A lone owned literal already has a storable shape. Keep its
                // identity so portable callers can check both preparation and
                // invocation, rather than erasing it to an indirect pointer.
                E::Block(source)
                    if let Some(tail) = source.tail.as_deref()
                        && matches!(
                            tail.kind,
                            E::Closure {
                                mode: Some("own" | "own mut" | "own once"),
                                ..
                            }
                        ) =>
                {
                    let block = self.block_statements(source)?;
                    let literal = self.partial_closure(tail, sig, solved)?;
                    if !sig.owned
                        && matches!(&literal.ty, Type::Closure(shape) if !shape.fields.is_empty())
                    {
                        return Err(invalid(
                            tail.span,
                            "a native function pointer requires a capture-free closure",
                        ));
                    }
                    let value = self.own(literal)?;
                    let block = self.complete_block(block, value, None, source.span)?;
                    self.node(inner.span, block.ty.clone(), C::Block(block))
                }
                E::Block(_) | E::If { .. } | E::Match { .. } | E::Comptime(_) | E::For { .. } => {
                    self.expr_inner(inner, CallHint::Closure(sig, solved), false)?
                }
                _ if constructor => {
                    let result = partial_subst_and_norm(
                        self.program(),
                        &self.env.generics,
                        &sig.result,
                        solved,
                    );
                    if result.is_none()
                        && let E::Case(name) = &inner.kind
                    {
                        return Err(invalid(inner.span, format!("cannot infer the result enum for '.{name}'"))
                            .hint(format!("Qualify the constructor as `EnumName.{name}` or specify the result type.")));
                    }
                    self.variant_value(inner, None, result.as_ref())?
                }
                _ => {
                    let hint = match self.lookup_decl(inner)? {
                        Some(Declaration::Function(id)) => {
                            Some(Type::Callable(Box::new(CallableSignature {
                                owned: sig.owned,
                                ..super::super::ffi::function_signature(
                                    &self.program().functions[id.0],
                                )
                            })))
                        }
                        _ => None,
                    };
                    self.expr(inner, hint.as_ref())?
                }
            };
            let param_decl = Some((param.span, param.name.as_str()));
            let actual = self.callable_signature(&value.ty).ok_or_else(|| {
                attach_param(
                    invalid(value.span, "expected a callable argument"),
                    param_decl,
                )
            })?;
            if actual.params.len() != sig.params.len() {
                return Err(attach_param(
                    invalid(
                        value.span,
                        "callback parameter count does not match its context",
                    ),
                    param_decl,
                ));
            }
            if !self.infer_callback_types(sig, &actual, solved) {
                return Err(attach_param(
                    invalid(
                        value.span,
                        "callback result does not match the method signature",
                    ),
                    param_decl,
                ));
            }
            return self.callback_argument(value, param.local.0, param.intent);
        }
        let checked = self.argument_with_hint(
            source,
            param.local.0,
            param.intent,
            CallHint::argument(param, hint.as_ref(), solved),
            Some((param.span, param.name.as_str())),
        )?;
        self.infer_argument(param, checked, solved)
    }

    fn boxed_callback_constraint<'a>(
        &self,
        param: &'a CheckedParam,
        actual: &Type,
    ) -> Option<(&'a CallableSignature, CallableSignature)> {
        let template = param.ty.boxed_callable()?;
        let Type::Box(payload) = actual else {
            return None;
        };
        if param.intent.access() == ParamIntent::Mut || actual.is_erased_box() {
            return None;
        }
        Some((template, self.callable_signature(payload)?))
    }

    fn infer_argument(
        &mut self,
        param: &CheckedParam,
        mut arg: CheckedArgument,
        solved: &mut [Option<Type>],
    ) -> Result<CheckedArgument> {
        let actual = self.normalize(&arg.value.ty);
        // With an incomplete interface the argument was checked as a concrete
        // box. Infer from its payload, then check the full erasure contract.
        if let Some((template, sig)) = self.boxed_callback_constraint(param, &actual) {
            self.infer_callback_types(template, &sig, solved);
            if let Some(target) = self.argument_hint(param, solved, arg.value.span)? {
                arg.value = self.erase_owner(arg.value, &target)?;
            }
        } else {
            self.unify_arg_with_coercion(&param.ty, &actual, param.intent, solved);
        }
        Ok(arg)
    }

    fn unify_arg_with_coercion(
        &self,
        param_ty: &Type,
        arg_ty: &Type,
        intent: ParamIntent,
        solved: &mut [Option<Type>],
    ) {
        if !self.unify_pattern(param_ty, arg_ty, solved) {
            match (intent, param_ty, arg_ty) {
                (
                    ParamIntent::RangeRead,
                    Type::Span(want),
                    Type::Array { elem, .. } | Type::List(elem),
                )
                | (
                    ParamIntent::RangeMut,
                    Type::MutSpan(want),
                    Type::Array { elem, .. } | Type::List(elem),
                ) => {
                    self.unify_pattern(want, elem, solved);
                }
                _ => {}
            }
        }
    }

    fn callback_argument(
        &self,
        value: CheckedExpr,
        parameter: usize,
        intent: ParamIntent,
    ) -> Result<CheckedArgument> {
        let acquisition = if matches!(value.ty, Type::FnPointer(_)) {
            Acquisition::Copy
        } else if intent == ParamIntent::Take {
            Acquisition::Move
        } else if self.callable_requires_exclusive_access(&value.ty) {
            Acquisition::Mut
        } else {
            Acquisition::Read
        };
        self.check_callable_access(&value, acquisition)?;
        Ok(CheckedArgument {
            parameter,
            acquisition,
            value,
        })
    }

    fn argument_hint(
        &self,
        param: &CheckedParam,
        solved: &[Option<Type>],
        span: Span,
    ) -> Result<Option<Type>> {
        partial_subst(&param.ty, solved)
            .map(|ty| {
                self.program().validate_const_type(&ty, span)?;
                Ok(self.normalize(&ty))
            })
            .transpose()
    }

    pub(super) fn check_pointer_slot(
        &self,
        intent: ParamIntent,
        value: &CheckedExpr,
        expected: Option<&Type>,
    ) -> Result<()> {
        if intent == ParamIntent::Mut
            && let Some(want @ Type::FnPointer(_)) = expected
            && self.normalize(want) != self.normalize(&value.ty)
        {
            return Err(invalid(
                value.span,
                "mutable function pointer slot requires an exact signature",
            ));
        }
        Ok(())
    }

    pub(super) fn verify_arg_type(
        &self,
        arg: &CheckedArgument,
        intent: ParamIntent,
        want: &Type,
    ) -> Result<()> {
        let coerced = match (intent, want, &arg.value.ty) {
            (
                ParamIntent::RangeRead,
                Type::Span(w),
                Type::Array { elem, .. } | Type::List(elem),
            ) if self.normalize(elem) == self.normalize(w)
                && arg.acquisition == Acquisition::Span =>
            {
                true
            }
            (
                ParamIntent::RangeMut,
                Type::MutSpan(w),
                Type::Array { elem, .. } | Type::List(elem),
            ) if self.normalize(elem) == self.normalize(w)
                && arg.acquisition == Acquisition::MutSpan =>
            {
                true
            }
            _ => false,
        };
        if !coerced {
            self.check_pointer_slot(intent.access(), &arg.value, Some(want))?;
            self.expect(arg.value.span, &arg.value.ty, Some(want))?;
        }
        Ok(())
    }

    fn value_argument(
        &mut self,
        source: &ast::Expr,
        intent: ParamIntent,
        expected: Option<&Type>,
        written: Option<ParamIntent>,
    ) -> Result<CheckedExpr> {
        let Some(option @ Type::Option(inner)) = expected else {
            return self.expr(source, expected);
        };
        if matches!(inner.as_ref(), Type::Option(_)) {
            return self.expr(source, expected);
        }
        // Keep explicit tags contextual. A typed expression may already
        // return an option; check it just once, without forcing its type.
        let mut operand = source;
        while let E::Group(expr) = &operand.kind {
            operand = expr;
        }
        let hint = match &operand.kind {
            E::Name(name) | E::Case(name) if name == "None" => Some(option),
            E::If { .. } | E::Block(_) | E::Match { .. } | E::Scope { .. } => Some(option),
            E::Call(callee, _) if matches!(&callee.kind, E::Name(name) | E::Case(name) if name == "Some") => {
                Some(option)
            }
            E::Array(_) | E::Repeat(..) | E::Case(_) => Some(inner.as_ref()),
            _ if super::expr::untyped_number(operand) => Some(inner.as_ref()),
            _ => None,
        };
        let mut value = self.expr(source, hint)?;
        // An optional read keeps the same text view as a required Str.
        if intent.access() == ParamIntent::Read && written.is_none() && **inner == Type::Str {
            value = self.borrow_str(value);
        }
        if &value.ty != inner.as_ref() {
            return Ok(value);
        }
        self.require_take(&value, written, None)?;
        let payload = self.own(value)?;
        Ok(self.node(
            source.span,
            option.clone(),
            C::Variant(VariantId::Some, vec![(0, payload)]),
        ))
    }

    // Also used by variant payloads. They consume like take parameters
    // without enabling call-only conversions such as optional lifting.
    pub(super) fn require_take(
        &self,
        value: &CheckedExpr,
        written: Option<ParamIntent>,
        param_decl: Option<(Span, &str)>,
    ) -> Result<()> {
        if written != Some(ParamIntent::Take) && value.place().is_some() && !self.is_copy(&value.ty)
        {
            let mut error =
                Diagnostic::invalid("V1002", "passing a named affine value requires take")
                    .at(value.span);
            if let Some((span, name)) = param_decl {
                error = with_related(
                    error,
                    span,
                    format!("parameter '{name}' takes ownership here"),
                );
            }
            return Err(error);
        }
        Ok(())
    }

    pub(super) fn argument(
        &mut self,
        source: &ast::Expr,
        parameter: usize,
        intent: ParamIntent,
        expected: Option<&Type>,
    ) -> Result<CheckedArgument> {
        self.argument_with_hint(source, parameter, intent, CallHint::Exact(expected), None)
    }

    // Only a declared [T] parameter lends elements. Inferring a generic
    // parameter as a stored view never enables this conversion.
    fn argument_with_hint(
        &mut self,
        source: &ast::Expr,
        parameter: usize,
        intent: ParamIntent,
        context: CallHint<'_>,
        param_decl: Option<(Span, &str)>,
    ) -> Result<CheckedArgument> {
        let range = intent.borrows_range();
        let intent = intent.access();
        let expected = context.exact();
        let (source, written) = match argument_intent(source) {
            // In f(mut xs.try_slice(r)?) the projection acquires the loan
            // before propagation; f receives the fresh success descriptor.
            (operand, Some(ParamIntent::Mut))
                if intent == ParamIntent::Mut && matches!(operand.kind, E::Propagate(_)) =>
            {
                (source, None)
            }
            other => other,
        };
        let intent_error = || {
            attach_param(
                Diagnostic::invalid(
                    "V1003",
                    match intent {
                        ParamIntent::Take => "argument intent does not match the parameter; use take to transfer ownership",
                        ParamIntent::Read | ParamIntent::RangeRead => "argument intent does not match the parameter; pass without mut or take",
                        ParamIntent::Mut | ParamIntent::RangeMut => "argument intent does not match the parameter; use mut for exclusive access to a place",
                    },
                )
                .at(source.span),
                param_decl,
            )
        };
        if written.is_some_and(|written| written != intent) {
            return Err(intent_error());
        }
        if written == Some(ParamIntent::Mut) && matches!(source.kind, E::Unary("mut", _)) {
            return Err(invalid(source.span, "duplicate mut on a projection"));
        }
        let view = range
            && matches!(
                (intent, expected),
                (ParamIntent::Read, Some(Type::Span(_)))
                    | (ParamIntent::Mut, Some(Type::MutSpan(_)))
            );
        let array = if view && let Some(Type::Span(elem) | Type::MutSpan(elem)) = expected {
            let len = match &source.kind {
                E::Array(items) => Some(Type::const_integer(items.len() as i128)),
                E::Repeat(_, len) => Some(self.checker.const_expression_type(
                    len,
                    &Type::Int,
                    &self.env,
                )?),
                _ => None,
            };
            len.map(|len| Type::Array {
                elem: elem.clone(),
                len: Box::new(len),
            })
        } else {
            None
        };
        let box_target = expected.filter(|ty| ty.is_erased_box());
        // An explicit take must acquire a named owner before erasure.
        // Fresh calls instead need the interface to infer closure parameters.
        let deferred_erasure = box_target
            .filter(|_| written == Some(ParamIntent::Take) && !matches!(source.kind, E::Call(..)));
        let dyn_target = match expected {
            Some(Type::Dyn(interface)) => Some(interface),
            _ => None,
        };
        let hint = if view {
            array.as_ref()
        } else if deferred_erasure.is_some()
            || (box_target.is_some() && intent == ParamIntent::Mut)
            || dyn_target.is_some()
            || (intent != ParamIntent::Read
                && expected.is_some_and(|ty| self.normalize(ty) == Type::Str))
        {
            None
        } else {
            expected
        };
        let mut value = match (context, &source.kind) {
            (CallHint::Boxed(..), E::Propagate(inner)) => {
                self.propagate(inner, context, source.span)
            }
            (CallHint::Boxed(..), E::Catch { value, handler }) => {
                self.catch(value, handler, context, source.span)
            }
            (CallHint::Closure(sig, outer), _) => {
                // Annotations refine a local copy. Only the checked payload
                // signature constrains the enclosing call.
                self.partial_closure(source, sig, &mut outer.to_vec())
            }
            _ if intent == ParamIntent::Mut => {
                self.expr_with_access(source, hint, written.is_some())
            }
            _ => self.value_argument(source, intent, hint, written),
        }
        .map_err(|err| {
            if err.primary == Some(source.span) {
                attach_param(err, param_decl)
            } else {
                err
            }
        })?;
        if intent == ParamIntent::Mut {
            value.require_storage()?;
            self.check_pointer_slot(intent, &value, expected)?;
            if written.is_none()
                && (matches!(value.kind, C::Place(_) | C::Project(..))
                    || matches!(expected, Some(Type::Callable(_) | Type::Dyn(_))))
            {
                return Err(intent_error());
            }
        }
        if range
            && intent == ParamIntent::Read
            && let Type::MutSpan(elem) = &value.ty
            && expected.is_none_or(
                |ty| matches!(ty, Type::Span(want) if self.normalize(elem) == self.normalize(want)),
            )
        {
            // Give the reborrow its own node, just like an explicit [..].
            let span = value.span;
            let elem = elem.clone();
            let (ty, kind) = Self::read_span_call(value, elem);
            value = self.node(span, ty, kind);
        }
        if matches!(expected, Some(Type::Callable(_))) {
            self.expect(source.span, &value.ty, expected)
                .map_err(|err| attach_param(err, param_decl))?;
            return self.callback_argument(value, parameter, intent);
        }
        if let Some(target) = dyn_target {
            value = self.erase_borrow(value, target, intent)?;
            return Ok(CheckedArgument {
                parameter,
                acquisition: if intent == ParamIntent::Mut {
                    Acquisition::Mut
                } else {
                    Acquisition::Read
                },
                value,
            });
        }
        if matches!(value.ty, Type::Dyn(_)) {
            return Err(attach_param(
                invalid(
                    value.span,
                    "a bare dyn place requires an explicit dyn parameter",
                ),
                param_decl,
            ));
        }
        if let Some(target) = deferred_erasure {
            value = self.own(value)?;
            value = self.erase_owner(value, target)?;
        }
        if is_scoped_callable(&value.ty) {
            return Err(attach_param(
                Diagnostic::invalid(
                    "V1005",
                    "scoped callable requires a resolved scoped parameter; it cannot pass as an ordinary value",
                )
                .at(source.span),
                param_decl,
            ));
        }
        let coercion = match (intent, expected, &value.ty) {
            (
                ParamIntent::Read,
                Some(Type::Span(want)),
                Type::Array { elem, .. } | Type::List(elem),
            ) if range && self.normalize(elem) == self.normalize(want) => Some(Acquisition::Span),
            (
                ParamIntent::Mut,
                Some(Type::MutSpan(want)),
                Type::Array { elem, .. } | Type::List(elem),
            ) if range && self.normalize(elem) == self.normalize(want) => {
                Some(Acquisition::MutSpan)
            }
            _ => None,
        };
        if coercion.is_none() {
            self.expect(source.span, &value.ty, expected)
                .map_err(|err| attach_param(err, param_decl))?;
        }
        let acquisition = match intent {
            ParamIntent::Read | ParamIntent::RangeRead => coercion.unwrap_or(Acquisition::Read),
            ParamIntent::Mut | ParamIntent::RangeMut => {
                if written.is_some() && !self.is_exclusive_projection(&value) {
                    let place = value.place().ok_or_else(|| {
                        attach_param(
                            invalid(value.span, "mut argument requires a writable place"),
                            param_decl,
                        )
                    })?;
                    if !range {
                        self.require_replaceable(place)?;
                    }
                    self.writable(place)?;
                } else if coercion.is_some() {
                    return Err(intent_error());
                }
                coercion.unwrap_or(Acquisition::Mut)
            }
            ParamIntent::Take if self.is_copy(&value.ty) => Acquisition::Copy,
            ParamIntent::Take => {
                self.require_take(&value, written, param_decl)?;
                value = self.own(value)?;
                Acquisition::Move
            }
        };
        if value.place().is_some() && acquisition == Acquisition::Copy {
            value.acquisition = Some(Acquisition::Copy);
        }
        Ok(CheckedArgument {
            parameter,
            acquisition,
            value,
        })
    }
}

pub(super) fn partial_subst(ty: &Type, solved: &[Option<Type>]) -> Option<Type> {
    if solved.is_empty() {
        return Some(ty.clone());
    }
    match ty {
        Type::Callable(sig) | Type::FnPointer(sig) => {
            let signature = Box::new(CallableSignature {
                effects: sig.effects.clone(),
                abi: sig.abi,
                owned: sig.owned,
                send: sig.send,
                share: sig.share,
                mode: sig.mode,
                params: sig
                    .params
                    .iter()
                    .map(|(intent, ty)| Some((*intent, partial_subst(ty, solved)?)))
                    .collect::<Option<_>>()?,
                result: partial_subst(&sig.result, solved)?,
            });
            Some(if matches!(ty, Type::Callable(_)) {
                Type::Callable(signature)
            } else {
                Type::FnPointer(signature)
            })
        }
        Type::Param(i) => solved.get(*i).and_then(Clone::clone),
        Type::Const(_) => {
            if solved
                .iter()
                .enumerate()
                .any(|(i, v)| v.is_none() && ty.contains_param(i))
            {
                None
            } else {
                Some(
                    ty.substitute(
                        &solved
                            .iter()
                            .enumerate()
                            .map(|(i, v)| v.clone().unwrap_or(Type::Param(i)))
                            .collect::<Vec<_>>(),
                    ),
                )
            }
        }
        Type::Array { elem, len } => Some(Type::Array {
            elem: Box::new(partial_subst(elem, solved)?),
            len: Box::new(partial_subst(len, solved)?),
        }),
        Type::Index(n) => Some(Type::Index(Box::new(partial_subst(n, solved)?))),
        Type::Mask(n) => Some(Type::Mask(Box::new(partial_subst(n, solved)?))),
        Type::Simd(elem, n) => Some(Type::Simd(
            Box::new(partial_subst(elem, solved)?),
            Box::new(partial_subst(n, solved)?),
        )),
        Type::RawPtr(m, elem) => Some(Type::RawPtr(*m, Box::new(partial_subst(elem, solved)?))),
        Type::Span(elem) => Some(Type::Span(Box::new(partial_subst(elem, solved)?))),
        Type::MutSpan(elem) => Some(Type::MutSpan(Box::new(partial_subst(elem, solved)?))),
        Type::Table(kind, row) => Some(Type::Table(*kind, Box::new(partial_subst(row, solved)?))),
        Type::List(elem) => Some(Type::List(Box::new(partial_subst(elem, solved)?))),
        Type::Deque(elem) => Some(Type::Deque(Box::new(partial_subst(elem, solved)?))),
        Type::Box(elem) => Some(Type::Box(Box::new(partial_subst(elem, solved)?))),
        Type::Dyn(interface) => {
            let mut missing = false;
            let interface = interface.map_types(|ty| {
                partial_subst(ty, solved).unwrap_or_else(|| {
                    missing = true;
                    Type::Void
                })
            });
            (!missing).then(|| Type::Dyn(Box::new(interface)))
        }
        Type::Sync(kind, elem) => Some(Type::Sync(*kind, Box::new(partial_subst(elem, solved)?))),
        Type::TaskHandle(elem) => Some(Type::TaskHandle(Box::new(partial_subst(elem, solved)?))),
        Type::ArenaVal(elem) => Some(Type::ArenaVal(Box::new(partial_subst(elem, solved)?))),
        Type::Pool(kind, elem) => Some(Type::pool(*kind, partial_subst(elem, solved)?)),
        Type::Range(elem) => Some(Type::Range(Box::new(partial_subst(elem, solved)?))),
        Type::Option(elem) => Some(Type::Option(Box::new(partial_subst(elem, solved)?))),
        Type::Result { ok, err } => Some(Type::result(
            partial_subst(ok, solved)?,
            partial_subst(err, solved)?,
        )),
        Type::Tuple(items) => Some(Type::Tuple(
            items
                .iter()
                .map(|t| partial_subst(t, solved))
                .collect::<Option<_>>()?,
        )),
        Type::Struct(id, args) => Some(Type::Struct(
            *id,
            args.iter()
                .map(|t| partial_subst(t, solved))
                .collect::<Option<_>>()?,
        )),
        Type::Enum(id, args) => Some(Type::Enum(
            *id,
            args.iter()
                .map(|t| partial_subst(t, solved))
                .collect::<Option<_>>()?,
        )),
        Type::Opaque(id, args) => Some(Type::Opaque(
            *id,
            args.iter()
                .map(|t| partial_subst(t, solved))
                .collect::<Option<_>>()?,
        )),
        Type::Map { key, value } => Some(Type::Map {
            key: Box::new(partial_subst(key, solved)?),
            value: Box::new(partial_subst(value, solved)?),
        }),
        Type::AssocProj {
            base,
            trait_ref,
            assoc,
        } => Some(Type::AssocProj {
            base: Box::new(partial_subst(base, solved)?),
            trait_ref: TraitRef {
                trait_id: trait_ref.trait_id,
                args: trait_ref
                    .args
                    .iter()
                    .map(|ty| partial_subst(ty, solved))
                    .collect::<Option<_>>()?,
            },
            assoc: assoc.clone(),
        }),
        _ => Some(ty.clone()),
    }
}

pub(super) fn partial_subst_and_norm(
    program: &CheckedProgram,
    env: &GenericParams,
    ty: &Type,
    solved: &[Option<Type>],
) -> Option<Type> {
    partial_subst(ty, solved).map(|t| t.normalize(program, env))
}

pub(super) fn argument_intent(source: &ast::Expr) -> (&ast::Expr, Option<ParamIntent>) {
    // Parentheses can surround either the whole argument or its operand.
    // Strip at most one intent so a nested access is still checked.
    let mut operand = source;
    let mut intent = None;
    loop {
        match &operand.kind {
            E::Group(inner) => operand = inner,
            E::Unary("mut", inner) if intent.is_none() => {
                intent = Some(ParamIntent::Mut);
                operand = inner;
            }
            E::Unary("take", inner) if intent.is_none() => {
                intent = Some(ParamIntent::Take);
                operand = inner;
            }
            _ => return (operand, intent),
        }
    }
}

fn with_related(mut error: Diagnostic, span: Span, label: String) -> Diagnostic {
    if span.file != FileId(u32::MAX) {
        error.related.push((span, label));
    }
    error
}

pub(super) fn owned_callback_error(span: Span) -> Diagnostic {
    Diagnostic::invalid("V1005", "expected owned callable, found scoped callable")
        .at(span)
        .hint("This contract requires an owned closure or plain function; a scoped callable cannot escape.")
}

fn attach_param(error: Diagnostic, param_decl: Option<(Span, &str)>) -> Diagnostic {
    if !error.related.is_empty() {
        return error;
    }
    if let Some((span, name)) = param_decl {
        with_related(error, span, format!("parameter '{name}' is declared here"))
    } else {
        error
    }
}
