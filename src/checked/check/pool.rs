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

pub(super) fn declarations(b: Builtins) -> impl IntoIterator<Item = (&'static str, Declaration)> {
    [
        ("Pool", Declaration::Pool(PoolKind::Pool)),
        ("Id", Declaration::Pool(PoolKind::Id)),
        ("PoolView", Declaration::Pool(PoolKind::PoolView)),
        ("PoolError", Declaration::Enum(b.pool_error_enum)),
    ]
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
            is_view: false,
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
                    span: builtin_span(),
                })
                .collect(),
            span: builtin_span(),
        });
        id
    }

    pub(super) fn register_pool(&mut self) {
        use ParamIntent::{Mut, Read, Take};
        use PoolOp::*;

        let item = Type::Param(0);
        let owner = Type::pool(PoolKind::Pool, item.clone());
        let id_ty = Type::pool(PoolKind::Id, item.clone());
        let view = Type::pool(PoolKind::PoolView, item.clone());
        let insert_error = Type::Tuple(vec![
            Type::Enum(self.checked.builtins.pool_error_enum, vec![]),
            item.clone(),
        ]);
        for (name, op, receiver, return_ty) in [
            ("try_insert", TryInsert, Mut, id_ty.clone()),
            ("get", Get, Read, Type::Option(Box::new(view))),
            ("inspect", Project, Read, Type::CaptureAddress),
            ("entry", Project, Mut, Type::CaptureAddress),
            ("remove", Remove, Mut, Type::Option(Box::new(item.clone()))),
        ] {
            let operand = if op == TryInsert {
                ("item", Take, item.clone())
            } else {
                ("id", Read, id_ty.clone())
            };
            let id = self.register_container_intrinsic(
                name,
                owner.clone(),
                Some("T"),
                vec![("self", receiver, owner.clone()), operand],
                return_ty,
                (op == TryInsert).then(|| insert_error.clone()),
                if op == Get {
                    vec![DependencySource::broad(0)]
                } else {
                    vec![]
                },
                BuiltinOp::Pool(op),
            );
            if op == Project {
                self.checked.functions[id.0].project_item(item.clone(), false);
            }
        }
    }
}
