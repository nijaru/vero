use super::*;

impl CheckedExpr {
    pub(in crate::checked) fn projects_through_pool_view(&self) -> bool {
        let mut ancestor = self;
        while let CheckedExprKind::Project(base, _) = &ancestor.kind {
            if matches!(base.ty, Type::Pool(PoolKind::PoolView, _)) {
                return true;
            }
            ancestor = base;
        }
        false
    }
}

pub(super) fn reject_pool_view_write(expr: &CheckedExpr) -> Result<()> {
    if expr.projects_through_pool_view() {
        return Err(
            Diagnostic::invalid("V1003", "cannot mutate through a read-only PoolView")
                .at(expr.span),
        );
    }
    Ok(())
}

pub(super) fn pool_declaration(name: &str, builtins: Builtins) -> Option<Declaration> {
    Some(Declaration::Pool(match name {
        "Pool" => PoolKind::Pool,
        "Id" => PoolKind::Id,
        "PoolView" => PoolKind::PoolView,
        "PoolError" => return Some(Declaration::Enum(builtins.pool_error_enum)),
        _ => return None,
    }))
}

pub(super) fn pool_type(kind: PoolKind, args: Vec<Type>, span: Span) -> Result<Type> {
    let [elem] = args
        .try_into()
        .map_err(|_| invalid(span, format!("{kind:?} expects one type argument")))?;
    Ok(Type::pool(kind, elem))
}

impl Checker<'_> {
    pub(super) fn register_pool_error(&mut self) -> EnumId {
        let id = EnumId(self.checked.enums.len());
        self.checked.enums.push(CheckedEnum {
            name: "PoolError".into(),
            is_pub: true,
            is_builtin: true,
            is_copy: true,
            is_clone: true,
            is_equal: true,
            is_hash: false,
            is_debug: true,
            is_order: false,
            generics: GenericParams::default(),
            variants: ["Allocation", "Exhausted"]
                .into_iter()
                .map(|name| CheckedVariant {
                    from: false,
                    name: name.into(),
                    payload: VariantPayload::Unit,
                })
                .collect(),
            span: builtin_span(),
        });
        id
    }

    pub(super) fn register_pool(&mut self) {
        use ParamIntent::{Mut, Read, Take};
        use PoolOp::*;

        let span = builtin_span();
        let item = Type::Param(0);
        let owner = Type::pool(PoolKind::Pool, item.clone());
        let id_ty = Type::pool(PoolKind::Id, item.clone());
        let view = Type::pool(PoolKind::PoolView, item.clone());
        let insert_error = Type::Tuple(vec![
            Type::Enum(self.checked.builtins.pool_error_enum, vec![]),
            item.clone(),
        ]);
        for (name, op, receiver, return_ty) in [
            ("new", New, None, owner.clone()),
            ("try_insert", TryInsert, Some(Mut), id_ty.clone()),
            ("get", Get, Some(Read), Type::Option(Box::new(view))),
            ("inspect", Project, Some(Read), Type::Void),
            ("entry", Project, Some(Mut), Type::Void),
            (
                "remove",
                Remove,
                Some(Mut),
                Type::Option(Box::new(item.clone())),
            ),
        ] {
            let result_header_err = (op == TryInsert).then(|| insert_error.clone());
            let call_ty = match op {
                Project => Type::CaptureAddress,
                TryInsert => Type::result(return_ty.clone(), insert_error.clone()),
                _ => return_ty.clone(),
            };
            let params: Vec<_> = receiver
                .map(|intent| ("self", intent, owner.clone()))
                .into_iter()
                .chain(match op {
                    New => None,
                    TryInsert => Some(("item", Take, item.clone())),
                    _ => Some(("id", Read, id_ty.clone())),
                })
                .enumerate()
                .map(|(i, (name, intent, ty))| CheckedParam {
                    local: LocalId(i),
                    name: name.into(),
                    intent,
                    regions: Vec::new(),
                    writeback_from: Vec::new(),
                    ty,
                    span,
                })
                .collect();
            let mut expr = |ty, acquisition, kind| {
                let id = ExprId(self.next_expr);
                self.next_expr += 1;
                CheckedExpr {
                    id,
                    span,
                    ty,
                    origins: OriginSet::new(),
                    loans: vec![],
                    acquisition,
                    kind,
                }
            };
            let args = params
                .iter()
                .map(|p| {
                    let acquisition = match p.intent {
                        Read => Acquisition::Read,
                        Mut => Acquisition::Mut,
                        Take => Acquisition::Move,
                    };
                    CheckedArgument {
                        parameter: p.local.0,
                        acquisition,
                        value: expr(
                            p.ty.clone(),
                            Some(acquisition),
                            CheckedExprKind::Place(CheckedPlace {
                                root: p.local,
                                projections: vec![],
                                ty: p.ty.clone(),
                                span,
                            }),
                        ),
                    }
                })
                .collect();
            let call = expr(
                call_ty.clone(),
                None,
                CheckedExprKind::Call(CallTarget::Builtin(BuiltinOp::Pool(op)), args),
            );
            let (statements, tail, ty) = if op == Project {
                (vec![CheckedStmt::YieldIfPresent(call)], None, Type::Void)
            } else {
                (vec![], Some(Box::new(call)), call_ty)
            };
            self.checked.functions.push(CheckedFunction {
                name: name.into(),
                inherent_on: Some(owner.clone()),
                impl_trait: None,
                impl_generic_count: 1,
                is_pub: true,
                is_builtin: true,
                generics: GenericParams {
                    params: vec![GenericParam {
                        name: "T".into(),
                        bounds: vec![],
                        implicit: false,
                        const_ty: None,
                        default: None,
                    }],
                    predicates: vec![],
                },
                locals: params
                    .iter()
                    .map(|p| CheckedLocal {
                        name: p.name.clone(),
                        ty: p.ty.clone(),
                        mutable: p.intent == Mut,
                        borrowed: false,
                        span,
                    })
                    .collect(),
                params,
                accessor: (op == Project).then(|| CheckedAccessor {
                    intent: if receiver == Some(Mut) {
                        ProjectionIntent::Mut
                    } else {
                        ProjectionIntent::Read
                    },
                    ty: item.clone(),
                }),
                return_ty,
                result_header_err,
                from_sources: if op == Get {
                    vec![DependencySource::broad(0)]
                } else {
                    vec![]
                },
                body: CheckedBlock {
                    span,
                    statements,
                    tail,
                    ty,
                    cleanup: vec![],
                    exit: Some(Exit::Return),
                },
                boundary: FunctionBoundary::Safe,
                may_suspend: false,
                once_captures: vec![],
                span,
            });
        }
    }

    pub(super) fn check_pool_item(&self, item: &Type, env: &TypeEnv, span: Span) -> Result<()> {
        if item.may_carry_view(&self.checked, &env.generics) {
            return Err(Diagnostic::invalid(
                "V1006",
                "Pool cannot store a dependent view or a type that may carry one",
            )
            .at(span));
        }
        Ok(())
    }
}
