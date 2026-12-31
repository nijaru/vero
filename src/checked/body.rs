#[path = "body/builtin.rs"]
mod builtin;
#[path = "body/call.rs"]
mod call;
#[path = "body/closure.rs"]
mod closure;
#[path = "body/collection_of.rs"]
mod collection_of;
#[path = "check/comptime.rs"]
mod comptime;
#[path = "body/construct.rs"]
mod construct;
#[path = "check/erasure.rs"]
pub(super) mod erasure;
#[path = "body/expr.rs"]
mod expr;
#[path = "check/ffi/body.rs"]
mod ffi;
#[path = "body/flow.rs"]
mod flow;
#[path = "body/gpu.rs"]
mod gpu;
#[path = "body/join.rs"]
mod join;
pub(super) use gpu::gpu_admission;
#[path = "body/math.rs"]
mod math;
#[path = "body/method.rs"]
mod method;
#[path = "body/numeric.rs"]
mod numeric;
#[path = "body/pattern.rs"]
mod pattern;
#[path = "body/place.rs"]
mod place;
#[path = "body/propagate.rs"]
mod propagate;
#[path = "body/reorder.rs"]
mod reorder;
#[path = "check/scope.rs"]
pub(super) mod scope;
#[path = "body/simd.rs"]
mod simd;
#[path = "body/table.rs"]
mod table;
#[path = "body/text.rs"]
mod text;
#[path = "body/traversal.rs"]
mod traversal;

use closure::callable_signature;
use place::YieldShape;

use erasure::erased_box;

use super::types::{collect_bound_traits, unify_pattern};
use super::*;
use CheckedExprKind as C;
use CheckedPatternKind as Pat;
use ast::{Condition, ExprKind as E, ForHead, PatternKind as P, StmtKind};

pub(super) use crate::checked::DefinitionOwner as Owner;

#[allow(clippy::too_many_arguments)]
pub(super) fn check(
    checker: &mut Checker<'_>,
    generics: GenericParams,
    self_ty: Option<Type>,
    impl_trait: Option<(TraitId, Vec<(String, Type)>)>,
    params: &[CheckedParam],
    from: &[DependencySource],
    ret: Type,
    err: Option<Type>,
    accessor: Option<(FnId, CheckedAccessor)>,
    owner: Owner,
    source: &ast::Block,
) -> Result<(Vec<CheckedLocal>, CheckedBlock)> {
    let function = match owner {
        Owner::Function(id) => Some(id),
        Owner::Test(_) => None,
    };
    let in_unsafe = function
        .is_some_and(|id| checker.checked.functions[id.0].boundary == FunctionBoundary::Unsafe);
    let reporting = function.is_some() && function == checker.reporting_entry;
    let mut body = Body {
        owner: Some(owner),
        reporting,
        scopes: Scopes::new(checker.import_site),
        checker,
        env: TypeEnv {
            generics,
            self_ty,
            impl_trait,
            allow_some: false,
            infer_signature_constraints: false,
        },
        infer_return: false,
        ret: ret.clone(),
        defining_opaque: match ret {
            Type::Opaque(id, _) => Some(id),
            _ => None,
        },
        err,
        locals: Vec::new(),
        registrars: Vec::new(),
        loops: Vec::new(),
        next_loop: 0,
        next_defer: 0,
        in_defer: false,
        in_unsafe,
        accessor,
        yield_sites: BTreeMap::new(),
        projection_roots: BTreeMap::new(),
        range_parameters: BTreeSet::new(),
        guard_bindings: BTreeSet::new(),
        outer_count: None,
        visit: None,
        visit_places: BTreeMap::new(),
        widen_index_at: None,
    };
    for p in params {
        let local = body.bind_local(
            &p.name,
            p.ty.clone(),
            p.intent.access() != ParamIntent::Read,
            p.span,
        )?;
        if p.intent.borrows_range() {
            body.range_parameters.insert(local);
        }
    }
    let mut block = body.callable_block(source)?;
    if let Type::Opaque(id, _) = &ret
        && body.program().opaques[id.0].hidden.is_none()
    {
        return Err(invalid(
            source.span,
            "no concrete return type for opaque result",
        ));
    }
    if body.accessor.is_some() {
        YieldShape {
            unvisited: body.yield_sites,
        }
        .check(&block)?;
    }
    block.exit = Some(if body.err.is_some() {
        Exit::ReturnOk
    } else {
        Exit::Return
    });
    let is_drop = body
        .env
        .impl_trait
        .as_ref()
        .is_some_and(|(trait_id, _)| *trait_id == body.checker.checked.builtins.drop_trait);
    let lending = function
        .map(|id| body.checker.checked.functions[id.0].lending.clone())
        .unwrap_or_default();
    let program = &body.checker.checked;
    let env = crate::mir::GenericTypeEnv::new(program);
    let mut mir = match owner {
        Owner::Function(id) => {
            let mut mir = crate::mir::lower::function_body(program, &env, id, &body.locals, &block);
            ownership::record_grants(program, params, &mut block, &mut mir.0);
            ownership::validate_body(program, id, &mir.0)?;
            mir
        }
        Owner::Test(index) => crate::mir::lower::test_body(
            program,
            &env,
            index,
            &program.tests[index],
            &body.locals,
            &block,
        ),
    };
    ownership::check(
        body.checker,
        &body.env.generics,
        params,
        &body.locals,
        from,
        is_drop,
        &ownership::CaptureBindings {
            lending,
            function,
            ..Default::default()
        },
        &[],
        None,
        &mut mir,
    )?;
    let program = &mut body.checker.checked;
    match owner {
        Owner::Function(id) => program.mir.functions.insert(id, mir),
        Owner::Test(index) => program.mir.tests.insert(index, mir),
    };
    Ok((body.locals, block))
}

pub(super) fn declaration_expression(
    checker: &mut Checker<'_>,
    env: TypeEnv,
    source: &ast::Expr,
    hint: Option<&Type>,
    owner: Option<FnId>,
) -> Result<CheckedExpr> {
    let mut body = expression_body(checker, env);
    body.owner = owner.map(Owner::Function);
    body.expr(source, hint)
}

fn expression_body<'a, 'h>(checker: &'a mut Checker<'h>, env: TypeEnv) -> Body<'a, 'h> {
    Body {
        owner: None,
        reporting: false,
        scopes: Scopes::new(checker.import_site),
        checker,
        env,
        infer_return: false,
        ret: Type::Void,
        defining_opaque: None,
        err: None,
        locals: Vec::new(),
        registrars: Vec::new(),
        loops: Vec::new(),
        next_loop: 0,
        next_defer: 0,
        in_defer: false,
        in_unsafe: false,
        accessor: None,
        yield_sites: BTreeMap::new(),
        projection_roots: BTreeMap::new(),
        range_parameters: BTreeSet::new(),
        guard_bindings: BTreeSet::new(),
        outer_count: None,
        visit: None,
        visit_places: BTreeMap::new(),
        widen_index_at: None,
    }
}

// A labelled break may occur under another loop or a traversal callback.
// Keep the caller's partial substitution with its target until we see a value.
#[derive(Clone)]
enum BreakHint {
    Exact(Option<Type>),
    Closure(Box<CallableSignature>, Vec<Option<Type>>),
}

impl BreakHint {
    fn context(&self) -> call::CallHint<'_> {
        match self {
            Self::Exact(ty) => call::CallHint::Exact(ty.as_ref()),
            Self::Closure(sig, solved) => call::CallHint::Closure(sig, solved),
        }
    }
}

#[derive(Clone)]
struct LoopContext {
    id: LoopId,
    label: Option<String>,
    // The context constrains each exit, but is not an incoming value.
    expected: BreakHint,
    result: Option<Type>,
    induction: Option<LocalId>,
    index_bounds: BTreeMap<LocalId, IndexBounds>,
}

#[derive(Clone)]
struct IndexBounds {
    lower: i128,
    upper: Type,
}

struct Visit {
    id: LoopId,
    outer_loops: usize,
    pending: Vec<PendingExit>,
}

struct ProtectedExit {
    value: CheckedExpr,
    owners: Vec<(ExprId, CheckedPlace)>,
    snapshots: BTreeMap<ExprId, usize>,
}

struct PendingExit {
    // An outer place protected through the producer call can stay in its
    // original storage until the selected exit takes it. Other components
    // cross the visitor boundary in the ordinary pending payload.
    protected: Option<ProtectedExit>,
    slot: LocalId,
    exit: Exit,
    payload: Type,
    span: Span,
}

struct ProjectionUse<'a> {
    context: call::CallHint<'a>,
    required: bool,
    pattern: &'a ast::Pattern,
    body: &'a ast::Block,
    otherwise: Option<&'a ast::Expr>,
}

type Locals = BTreeMap<String, LocalId>;

#[derive(Clone, Default)]
struct Scope {
    locals: Locals,
    import: Option<Span>,
}

// Block tails can be checked after siblings. Suspend imports together with
// locals, and expose the active HIR environment to the shared trait resolver.
struct Scopes<'h> {
    frames: Vec<Scope>,
    callable_start: usize,
    active: &'h std::cell::Cell<Option<Span>>,
    outer: Option<Span>,
}

impl Clone for Scopes<'_> {
    fn clone(&self) -> Self {
        Self {
            frames: self.frames.clone(),
            callable_start: self.callable_start,
            active: self.active,
            outer: self.active.get(),
        }
    }
}

impl Drop for Scopes<'_> {
    fn drop(&mut self) {
        self.active.set(self.outer);
    }
}

impl<'h> Scopes<'h> {
    fn new(active: &'h std::cell::Cell<Option<Span>>) -> Self {
        Self {
            frames: vec![Scope::default()],
            callable_start: 0,
            active,
            outer: active.take(),
        }
    }

    fn len(&self) -> usize {
        self.frames.len()
    }
    fn last(&self) -> Option<&Locals> {
        self.frames.last().map(|frame| &frame.locals)
    }
    fn last_mut(&mut self) -> Option<&mut Locals> {
        self.frames.last_mut().map(|frame| &mut frame.locals)
    }

    fn import(&mut self, span: Span) {
        self.frames.last_mut().unwrap().import = Some(span);
        self.active.set(Some(span));
    }

    fn push(&mut self, locals: Locals) {
        self.frames.push(Scope {
            locals,
            import: self.active.get(),
        });
    }

    fn pop(&mut self) -> Option<Locals> {
        let frame = self.frames.pop()?;
        self.active.set(self.frames.last().and_then(|f| f.import));
        Some(frame.locals)
    }

    fn split_off(&mut self, outer: usize) -> Vec<Scope> {
        let inner = self.frames.split_off(outer);
        self.active.set(self.frames.last().and_then(|f| f.import));
        inner
    }

    fn extend(&mut self, inner: Vec<Scope>) {
        self.frames.extend(inner);
        self.active.set(self.frames.last().and_then(|f| f.import));
    }
}

struct Body<'a, 'h> {
    owner: Option<Owner>,
    checker: &'a mut Checker<'h>,
    env: TypeEnv,
    ret: Type,
    defining_opaque: Option<OpaqueId>,
    err: Option<Type>,
    locals: Vec<CheckedLocal>,
    scopes: Scopes<'h>,
    // Lexical registrar and number of loops enclosing its declaration.
    registrars: Vec<(LocalId, usize)>,
    loops: Vec<LoopContext>,
    next_loop: usize,
    next_defer: usize,
    in_defer: bool,
    in_unsafe: bool,
    reporting: bool,
    accessor: Option<(FnId, CheckedAccessor)>,
    yield_sites: BTreeMap<ExprId, Span>,
    // Only projections rooted in self may be forwarded by yield.
    projection_roots: BTreeMap<LocalId, LocalId>,
    range_parameters: BTreeSet<LocalId>,
    guard_bindings: BTreeSet<LocalId>,
    infer_return: bool,
    outer_count: Option<usize>,
    visit: Option<Visit>,
    visit_places: BTreeMap<LocalId, CheckedPlace>,
    widen_index_at: Option<Span>,
}

impl Body<'_, '_> {
    fn program(&self) -> &CheckedProgram {
        &self.checker.checked
    }

    fn unify_pattern(&self, pattern: &Type, target: &Type, bindings: &mut [Option<Type>]) -> bool {
        unify_pattern(
            self.program(),
            &self.env.generics,
            pattern,
            target,
            bindings,
        )
    }

    fn is_simd_lane(&self, ty: &Type) -> bool {
        ty.is_simd_lane_in(self.program(), &self.env.generics)
    }

    fn is_copy(&self, ty: &Type) -> bool {
        ty.is_copy_in(self.program(), &self.env.generics)
    }

    fn return_hint(&self, ty: &Type) -> Option<Type> {
        if matches!(ty, Type::Opaque(id, _) if Some(*id) == self.defining_opaque) {
            self.callable_signature(ty)
                .map(|sig| Type::Callable(Box::new(sig)))
        } else {
            Some(ty.clone())
        }
    }

    fn infer_hidden(&mut self, published: &Type, actual: &Type, span: Span) -> Result<()> {
        let Type::Opaque(id, _) = published else {
            return Ok(());
        };
        if Some(*id) != self.defining_opaque {
            return Ok(());
        }
        let hidden = self.normalize(actual);
        if hidden == Type::Never {
            return Ok(());
        }
        let opaque = &self.program().opaques[id.0];
        if let Some(existing) = &opaque.hidden
            && *existing != hidden
        {
            return Err(invalid(
                span,
                "return paths have different concrete types for opaque result",
            ));
        }
        if let Some(sig) = &opaque.callable
            && !self
                .callable_signature(&hidden)
                .is_some_and(|actual| sig.map_types(|ty| self.normalize(ty)).accepts(&actual))
        {
            return Err(invalid(
                span,
                "hidden type must match the opaque owned callable signature",
            ));
        }
        for bound in &opaque.bounds {
            if !hidden.implements_trait(self.program(), &self.env.generics, bound) {
                return Err(invalid(
                    span,
                    format!(
                        "hidden type does not implement {}",
                        bound.display_in(self.program(), &self.env.generics)
                    ),
                ));
            }
        }
        if !opaque.dependent && hidden.may_carry_view(self.program(), &self.env.generics) {
            return Err(invalid(
                span,
                "opaque view result requires a `from` dependency",
            ));
        }
        self.checker.checked.opaques[id.0].hidden = Some(hidden);
        Ok(())
    }

    fn callable_signature(&self, ty: &Type) -> Option<CallableSignature> {
        match ty {
            Type::Opaque(id, args) => self.program().opaques[id.0].callable.as_ref().map(|sig| {
                sig.map_types(|t| {
                    t.substitute_and_normalize(self.program(), &self.env.generics, args)
                })
            }),
            Type::Param(i) => self
                .env
                .generics
                .params
                .get(*i)?
                .callable
                .as_ref()
                .map(|(_, sig)| sig.clone()),
            // A function pointer can satisfy an owned contract without
            // changing its representation (including on incoming join edges).
            Type::FnPointer(sig) => Some(CallableSignature {
                owned: true,
                ..(**sig).clone()
            }),
            _ => callable_signature(ty).cloned(),
        }
    }

    fn expect(&self, span: Span, actual: &Type, expected: Option<&Type>) -> Result<()> {
        if matches!(expected, Some(Type::Callable(want)) if want.owned)
            && closure::is_scoped_callable(actual)
        {
            return Err(call::owned_callback_error(span));
        }
        if matches!(expected, Some(Type::FnPointer(_))) && closure::is_scoped_callable(actual) {
            return Err(Diagnostic::invalid(
                "V1005",
                "scoped callable cannot escape as a function pointer",
            )
            .at(span));
        }
        if let Some(Type::FnPointer(want)) = expected
            && want.owned
            && matches!(actual, Type::Closure(_) | Type::Opaque(..))
        {
            return self.expect(span, actual, Some(&Type::Callable(want.clone())));
        }
        if let Some(Type::Callable(want)) = expected
            && let Some(got) = match actual {
                Type::Closure(shape) => Some(shape.argument_signature(self.program())),
                _ => self.callable_signature(actual).map(std::borrow::Cow::Owned),
            }
            && want
                .map_types(|t| self.normalize(t))
                .accepts(&got.map_types(|t| self.normalize(t)))
        {
            for (required, trait_id) in [
                (want.send, self.program().builtins.send_trait),
                (want.share, self.program().builtins.share_trait),
            ] {
                if required {
                    let bound = TraitRef {
                        trait_id,
                        args: vec![],
                    };
                    if !actual.implements_trait(self.program(), &self.env.generics, &bound) {
                        return Err(invalid(
                            span,
                            format!(
                                "{} does not implement {}",
                                actual.display_in(self.program(), &self.env.generics),
                                bound.display_in(self.program(), &self.env.generics),
                            ),
                        ));
                    }
                }
            }
            return Ok(());
        }
        if self.widen_index_at == Some(span)
            && expected.is_some_and(|ty| self.normalize(ty) == Type::Int)
            && matches!(self.normalize(actual), Type::Index(_))
        {
            return Ok(());
        }
        expect_in(self.program(), &self.env.generics, span, actual, expected)
    }

    fn normalize(&self, ty: &Type) -> Type {
        ty.normalize(self.program(), &self.env.generics)
    }

    fn ty(&mut self, ty: &ast::Type) -> Result<Type> {
        self.checker.ty_in(ty, &mut self.env)
    }

    fn callable_block(&mut self, source: &ast::Block) -> Result<CheckedBlock> {
        let block = self.block(source, None, true)?;
        if block.ty != Type::Never {
            let span = source.tail.as_ref().map_or(source.span, |e| e.span);
            if self.ret == Type::Void
                && let Some(tail) = &block.tail
            {
                scope::check_unit_tail(tail)?;
                self.check_must_use(tail)?;
            }
            if self.ret != Type::Void || block.ty != Type::Void {
                return Err(invalid(
                    span,
                    "a value requires an explicit `return`; only unit can fall through",
                ));
            }
        }
        Ok(block)
    }

    fn bind_local(&mut self, name: &str, ty: Type, mutable: bool, span: Span) -> Result<LocalId> {
        if name != "_"
            && let Some(id) = self.scopes.frames[self.scopes.callable_start..]
                .iter()
                .rev()
                .find_map(|scope| scope.locals.get(name))
        {
            let mut error = invalid(
                span,
                format!("binding '{name}' would hide an existing local or parameter"),
            );
            error
                .related
                .push((self.locals[id.0].span, "previous binding here".into()));
            return Err(error);
        }
        Ok(self.local(name, ty, mutable, span))
    }

    fn local(&mut self, name: &str, ty: Type, mutable: bool, span: Span) -> LocalId {
        let id = LocalId(self.locals.len());
        self.locals.push(CheckedLocal {
            name: name.into(),
            ty,
            mutable,
            borrowed: false,
            span,
        });
        // A discard still has storage and cleanup, but no lexical binding.
        if name != "_" {
            self.scopes.last_mut().unwrap().insert(name.into(), id);
        }
        id
    }

    fn find_local(&self, name: &str) -> Option<LocalId> {
        let id = self
            .scopes
            .frames
            .iter()
            .rev()
            .find_map(|scope| scope.locals.get(name).copied())?;
        // An explicit import may hide a parameter or local, but never removes
        // the original storage or changes its cleanup order.
        let local = self.locals[id.0].span;
        if let Some(site) = self.checker.import_site.get()
            && site.file == local.file
            && let Some(file) = self.checker.hir.files.get(&site.file)
            && file
                .local_imports(site.end)
                .any(|scope| scope.start > local.start && scope.bindings.contains_key(name))
        {
            return None;
        }
        Some(id)
    }

    fn lookup(&self, expr: &ast::Expr) -> Result<Option<Binding>> {
        let parts = path(expr);
        if parts
            .first()
            .is_some_and(|name| self.find_local(name).is_some())
        {
            return Ok(None);
        }
        self.checker.lookup(expr.span, parts.into_iter())
    }

    fn lookup_decl(&self, expr: &ast::Expr) -> Result<Option<Declaration>> {
        let parts = path(expr);
        if parts.is_empty()
            || parts
                .first()
                .is_some_and(|name| self.find_local(name).is_some())
        {
            return Ok(None);
        }
        self.checker.lookup_decl(expr.span, &parts)
    }

    fn node(&mut self, span: Span, ty: Type, kind: C) -> CheckedExpr {
        let id = ExprId(self.checker.next_expr);
        self.checker.next_expr += 1;
        CheckedExpr {
            id,
            span,
            ty,
            kind,
            acquisition: None,
        }
    }
}
