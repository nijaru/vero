//! Type and callable checking for lexical task registrars.
use super::*;

impl Checker<'_> {
    pub(in crate::checked::check) fn register_scope(&mut self) {
        self.checked.builtins.spawn_error = self.register_sync_enum("SpawnError", &["Refused"]);
    }
}

pub(in crate::checked::check) fn scope_type(
    declaration: Declaration,
    args: Vec<Type>,
    span: Span,
) -> Result<Type> {
    match (declaration, args.as_slice()) {
        (Declaration::Scope, []) => Ok(Type::Scope),
        (Declaration::TaskHandle, [result]) => Ok(Type::TaskHandle(Box::new(result.clone()))),
        (Declaration::Scope, _) => Err(invalid(span, "Scope does not take type arguments")),
        (Declaration::TaskHandle, _) => Err(invalid(span, "TaskHandle expects one result type")),
        _ => unreachable!("scope declaration"),
    }
}

/// A block tail is still a value. Diagnose the expression producing the
/// handle, not the outer scope or the enclosing function's return type.
pub(super) fn check_unit_tail(mut value: &CheckedExpr) -> Result<()> {
    while let C::Scope { body, .. } | C::Block(body) = &value.kind
        && let Some(tail) = &body.tail
    {
        value = tail;
    }
    check_discard(value)?;
    if matches!(&value.ty, Type::TaskHandle(result) if **result == Type::Void) {
        return Err(invalid(value.span, "the block ends with a TaskHandle[void], not void")
            .hint("End the expression with `;` inside the block to leave the task to its scope, or bind the handle and join it."));
    }
    Ok(())
}

pub(super) fn check_discard(value: &CheckedExpr) -> Result<()> {
    match &value.ty {
        Type::Result { ok, .. } if matches!(ok.as_ref(), Type::TaskHandle(_)) => {
            Err(invalid(value.span, "task admission result must be used"))
        }
        Type::TaskHandle(result) if **result != Type::Void => {
            Err(invalid(value.span, "non-void TaskHandle must be used"))
        }
        _ => Ok(()),
    }
}

pub(super) struct Task {
    pub registrar: LocalId,
    pub input: Option<Box<CheckedArgument>>,
}

impl Body<'_, '_> {
    pub(super) fn scope_block(
        &mut self,
        name: Option<&str>,
        options: &[ast::Argument],
        source: &ast::Block,
        expected: Option<&Type>,
        span: Span,
    ) -> Result<(Type, C)> {
        let deadline = match options {
            [] if name.is_some() => None,
            [arg] if arg.name.as_deref() == Some("deadline") => {
                let instant = Type::Struct(self.program().builtins.instant_struct, vec![]);
                Some(Box::new(self.value(&arg.value, Some(&instant))?))
            }
            _ => {
                return Err(invalid(
                    span,
                    "scope expects `deadline: Instant` as its only option (required for scope.cleanup)",
                ));
            }
        };
        self.scopes.push(BTreeMap::new());
        let registrar = name
            .map(|name| self.bind_local(name, Type::Scope, false, span))
            .transpose()?;
        if let Some(id) = registrar {
            self.registrars.push((id, self.loops.len()));
        }
        let body = self.block(source, expected, true);
        if registrar.is_some() {
            self.registrars.pop();
        }
        self.scopes.pop();
        let body = body?;
        Ok((
            body.ty.clone(),
            C::Scope {
                registrar,
                deadline,
                body,
            },
        ))
    }

    pub(super) fn scope_method(
        &mut self,
        receiver: CheckedExpr,
        ty: Type,
        name: &str,
        explicit: Option<&[Type]>,
        args: &[ast::Argument],
        span: Span,
    ) -> Result<(Type, C)> {
        if explicit.is_some() {
            return Err(invalid(
                span,
                "task method does not take explicit type arguments",
            ));
        }
        let (result, op, acquisition, value) = match (ty, name, args) {
            (Type::Scope, "spawn", [arg]) if arg.name.is_none() => {
                return self.spawn(receiver, None, &arg.value);
            }
            (Type::Scope, "spawn", [input, task])
                if input.name.is_none() && task.name.is_none() =>
            {
                let input = self.argument(&input.value, 0, ParamIntent::Take, None)?;
                let b = &self.program().builtins;
                for marker in [b.storable_trait, b.send_trait] {
                    self.require_task_marker(
                        &input.value.ty,
                        marker,
                        "spawn input",
                        input.value.span,
                    )?;
                }
                return self.spawn(receiver, Some(input), &task.value);
            }
            (Type::Scope, "spawn", _) => {
                return Err(invalid(
                    span,
                    "expected spawn(task) or spawn(input, task) with positional arguments",
                ));
            }
            (Type::Scope, "cancel", []) => (
                Type::Void,
                BuiltinOp::ScopeCancel,
                Acquisition::Read,
                receiver,
            ),
            (Type::Scope, "is_cancelled", []) => (
                Type::Bool,
                BuiltinOp::ScopeIsCancelled,
                Acquisition::Read,
                receiver,
            ),
            (Type::TaskHandle(result), "join", []) => {
                // Abandoned results are destroyed by the pinned producer.
                // Only delivery can move the result to another worker.
                self.require_task_marker(
                    &result,
                    self.program().builtins.send_trait,
                    "task result",
                    span,
                )?;
                (
                    *result,
                    BuiltinOp::TaskJoin,
                    Acquisition::Move,
                    self.consume_receiver(receiver)?,
                )
            }
            _ => return Err(invalid(span, "invalid task method or argument list")),
        };
        Ok((
            result,
            C::Call(
                CallTarget::Builtin(op),
                vec![CheckedArgument {
                    parameter: 0,
                    acquisition,
                    value,
                }],
            ),
        ))
    }

    fn spawn(
        &mut self,
        receiver: CheckedExpr,
        input: Option<CheckedArgument>,
        source: &ast::Expr,
    ) -> Result<(Type, C)> {
        let Some(registrar) = receiver
            .place()
            .filter(|place| place.projections.is_empty())
        else {
            return Err(invalid(
                receiver.span,
                "spawn requires a borrowed Scope registrar",
            ));
        };
        let mut closure = source;
        while let E::Group(inner) = &closure.kind {
            closure = inner;
        }
        let E::Closure {
            captures,
            mode,
            parameters,
            result,
            body,
        } = &closure.kind
        else {
            return Err(invalid(
                source.span,
                "spawn requires a registrar-bound task closure, not a scoped callable",
            ));
        };
        let mut error = Type::Enum(self.program().builtins.spawn_error, Vec::new());
        if let Some(arg) = &input {
            if !matches!(parameters.as_slice(), [p] if matches!(p.intent, None | Some(ast::Intent::Take)))
            {
                return Err(invalid(
                    source.span,
                    "spawn with an input requires one task parameter taken by ownership",
                ));
            }
            error = Type::Tuple(vec![error, arg.value.ty.clone()]);
        } else if !parameters.is_empty() {
            return Err(invalid(source.span, "task closure must take no parameters"));
        }
        let task = self.closure(
            closure.span,
            captures.as_deref(),
            *mode,
            parameters,
            result.as_ref(),
            body,
            None,
            None,
            Some(closure::Site::Task(Task {
                registrar: registrar.root,
                input: input.map(Box::new),
            })),
        )?;
        let Type::Closure(shape) = &task.ty else {
            unreachable!()
        };
        let result = self.normalize(&shape.signature.result);
        let direct = shape.function;
        Ok((
            Type::result(Type::TaskHandle(Box::new(result)), error),
            C::Spawn {
                registrar: Box::new(receiver),
                task: Box::new(task),
                direct,
            },
        ))
    }

    pub(super) fn check_task_capture(
        &self,
        ty: &Type,
        formation: Acquisition,
        accesses: &[CaptureAccess],
        span: Span,
    ) -> Result<()> {
        let program = self.program();
        let generics = &self.env.generics;
        let marker = |access| {
            if access == Acquisition::Read {
                program.builtins.share_trait
            } else {
                program.builtins.send_trait
            }
        };
        let check = |ty: &Type, access, site| {
            self.require_task_marker(ty, marker(access), "task capture", site)
        };
        if accesses.is_empty() || matches!(formation, Acquisition::Copy | Acquisition::Move) {
            return check(ty, formation, span);
        }
        for access in accesses {
            let mut ty = ty.clone();
            let mut fields = None;
            for part in &access.path {
                match *part {
                    LoanProjection::Field(field) => ty = ty.project_field(program, generics, field),
                    LoanProjection::Region(region) => {
                        fields =
                            Some(&super::super::super::regions::definition(program, region).fields)
                    }
                    _ => unreachable!("checked capture path"),
                }
            }
            if let Some(fields) = fields {
                for &field in fields {
                    check(
                        &ty.project_field(program, generics, field),
                        access.acquisition,
                        access.span,
                    )?;
                }
            } else {
                check(&ty, access.acquisition, access.span)?;
            }
        }
        Ok(())
    }

    fn require_task_marker(
        &self,
        ty: &Type,
        marker: TraitId,
        subject: &str,
        span: Span,
    ) -> Result<()> {
        let program = self.program();
        if matches!(ty, Type::Map { .. }) && ty.may_carry_view(program, &self.env.generics) {
            return Err(Diagnostic::invalid(
                "V1005",
                format!("{subject} cannot carry a map with borrowed entries"),
            )
            .at(span));
        }
        if ty.implements_trait(
            program,
            &self.env.generics,
            &TraitRef {
                trait_id: marker,
                args: vec![],
            },
        ) {
            Ok(())
        } else {
            Err(invalid(
                span,
                format!(
                    "{subject} of type {} requires {}",
                    ty.display_in(program, &self.env.generics),
                    program.traits[marker.0].name
                ),
            ))
        }
    }
}
