use super::super::check::gpu_decl::admission;
use super::super::gpu::{Admission, GpuOp, GpuType};
use super::*;

pub(in crate::checked) fn gpu_admission(
    checker: &mut Checker<'_>,
    params: &[CheckedParam],
    generics: GenericParams,
    source: &ast::Expr,
) -> Result<Admission> {
    let mut body = super::expression_body(checker, TypeEnv::from_generics(generics, None));
    for p in params {
        body.local(&p.name, p.ty.clone(), false, p.span);
    }
    let value = body.expr(source, Some(&Type::Bool))?;
    admission(&value, params, body.program())
}

impl Body<'_, '_> {
    fn gpu_type(&self, kind: GpuType, args: Vec<Type>) -> Type {
        Type::Struct(
            *self
                .program()
                .gpu
                .types
                .iter()
                .find(|(_, (k, _))| *k == kind)
                .unwrap()
                .0,
            args,
        )
    }

    pub(super) fn gpu_subscript(
        &mut self,
        ty: &Type,
        source: &ast::Expr,
        span: Span,
    ) -> Result<Option<(Type, CheckedExpr)>> {
        let ty = self.normalize(ty);
        let Some((kind, args)) = self.program().gpu.descriptor(&ty) else {
            return Ok(None);
        };
        Ok(Some(match (kind, args) {
            (GpuType::Span | GpuType::MutSpan, [elem]) => {
                (elem.clone(), self.integer_operand(source)?)
            }
            (GpuType::Tile, [elem, r, c]) => {
                let out = self.gpu_type(GpuType::TileRow, vec![elem.clone(), c.clone()]);
                let bound = Type::Index(Box::new(r.clone()));
                (out, self.value(source, Some(&bound))?)
            }
            (GpuType::TileRow, [elem, c]) => {
                let elem = elem.clone();
                let bound = Type::Index(Box::new(c.clone()));
                (elem, self.value(source, Some(&bound))?)
            }
            _ => return Err(invalid(span, "GPU descriptor does not support indexing")),
        }))
    }

    pub(super) fn gpu_method(
        &mut self,
        recv: &CheckedExpr,
        name: &str,
        written: Option<&[ast::TypeArgument]>,
        args: &[ast::Argument],
        span: Span,
    ) -> Result<Option<(Type, C)>> {
        let recv_ty = self.normalize(&recv.ty);
        let Some((kind, shape)) = self.program().gpu.descriptor(&recv_ty) else {
            return Ok(None);
        };
        let op = match (kind, name) {
            (GpuType::Device, "submit") => 0,
            (GpuType::Grid, "partition") => 1,
            (GpuType::Block, "tabulate") => 2,
            _ => return Ok(None),
        };
        if written.is_some() || args.iter().any(|a| a.name.is_some()) {
            return Err(invalid(
                span,
                "expected inferred types and positional GPU arguments",
            ));
        }
        let arg = |parameter, acquisition, value| CheckedArgument {
            parameter,
            acquisition,
            value,
        };
        let mut checked = vec![arg(0, Acquisition::Read, recv.clone())];
        let (ty, op) = match (op, args) {
            (0, [kernel, forwarded @ ..]) => {
                let (head, written) = match &kernel.value.kind {
                    E::Specialize(head, args) => (head.as_ref(), Some(args.clone())),
                    E::Index(head, args) => (head.as_ref(), Some(Self::expr_generic_args(args))),
                    _ => (&kernel.value, None),
                };
                let not_kernel = || {
                    invalid(
                        kernel.value.span,
                        "submit needs a checked kernel[gpu] declaration",
                    )
                };
                let Some(decl @ Declaration::Function(id)) = self.lookup_decl(head)? else {
                    return Err(not_kernel());
                };
                let metadata = self.program().gpu.kernels.get(&id).ok_or_else(not_kernel)?;
                let mut signature = self.program().functions[id.0].clone();
                if forwarded.len() != signature.params.len() {
                    return Err(invalid(
                        span,
                        "kernel argument count does not match its signature",
                    ));
                }
                signature.params[0].ty = self.gpu_type(GpuType::Launch, metadata.shape.to_vec());
                let explicit = written
                    .as_deref()
                    .map(|args| self.written_generic_args(decl, args, kernel.value.span))
                    .transpose()?
                    .flatten();
                let (_, types, actual) = self.arguments_against(
                    id,
                    signature,
                    vec![],
                    None,
                    explicit.as_deref(),
                    forwarded,
                    super::call::CallHint::Exact(None),
                    span,
                )?;
                checked.extend(actual.into_iter().map(|mut arg| {
                    arg.parameter += 1;
                    arg
                }));
                let Some(Declaration::Enum(error)) = self
                    .checker
                    .resolve_standard(&["gpu".into(), "Error".into()])
                else {
                    unreachable!()
                };
                return Ok(Some((
                    Type::result(
                        self.gpu_type(GpuType::Completion, vec![Type::Void]),
                        Type::Enum(error, vec![]),
                    ),
                    C::Call(
                        CallTarget::Builtin(BuiltinOp::GpuSubmit(id, types)),
                        checked,
                    ),
                )));
            }
            (1, [xs]) => {
                let xs = self.argument(&xs.value, 1, ParamIntent::Mut, None)?;
                let Some((GpuType::MutSpan, [elem])) = self.program().gpu.descriptor(&xs.value.ty)
                else {
                    return Err(invalid(
                        xs.value.span,
                        "partition needs an exclusive DeviceMutSpan",
                    ));
                };
                let ty = self.gpu_type(GpuType::Partition, vec![elem.clone()]);
                checked.push(xs);
                (ty, GpuOp::Partition)
            }
            (2, [cell]) => {
                let [r, c] = shape else { unreachable!() };
                let shape = [r.clone(), c.clone()];
                let E::Closure {
                    mode,
                    parameters,
                    result,
                    body,
                } = &cell.value.kind
                else {
                    return Err(invalid(
                        cell.value.span,
                        "tabulate requires a checked cell closure",
                    ));
                };
                let hints = shape
                    .each_ref()
                    .map(|n| (ParamIntent::Read, Type::Index(Box::new(n.clone()))));
                let cell = self.closure(
                    cell.value.span,
                    mode.as_deref(),
                    parameters,
                    result.as_ref(),
                    body,
                    None,
                    Some(super::closure::ClosureHints {
                        params: &hints,
                        solved: None,
                        result: None,
                        effects: &CallableEffects::default(),
                    }),
                    None,
                )?;
                let Type::Closure(closure) = &cell.ty else {
                    unreachable!()
                };
                let elem = closure.signature.result.clone();
                if closure.signature.params != hints
                    || !transfer::facts(self.program(), &self.env.generics, &elem).transfer
                    || closure.signature.mode != CallableMode::Serial
                {
                    return Err(invalid(
                        cell.span,
                        "tabulate needs a read-only (Index[R], Index[C]) callback returning a Transfer value",
                    ));
                }
                let ty = self.gpu_type(
                    GpuType::Tile,
                    vec![elem, shape[0].clone(), shape[1].clone()],
                );
                let target = closure.function;
                checked.push(arg(1, Acquisition::Read, cell));
                (ty, GpuOp::Tabulate(Some(target)))
            }
            _ => return Err(invalid(span, "incorrect GPU argument count")),
        };
        Ok(Some((
            ty,
            C::Call(CallTarget::Builtin(BuiltinOp::Gpu(op)), checked),
        )))
    }

    pub(super) fn gpu_partition_element(&self, ty: &Type) -> Option<Type> {
        match self.program().gpu.descriptor(ty) {
            Some((GpuType::Partition, [elem])) => Some(elem.clone()),
            _ => None,
        }
    }
}
