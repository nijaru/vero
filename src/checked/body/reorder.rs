use super::*;

impl Body<'_, '_> {
    pub(super) fn reorder_method(
        &mut self,
        base: &CheckedExpr,
        name: &str,
        args: &[ast::Argument],
        span: Span,
    ) -> Result<Option<(Type, C)>> {
        if !matches!(
            base.ty,
            Type::Array { .. } | Type::List(_) | Type::MutSpan(_)
        ) {
            return Ok(None);
        }
        let op = match name {
            "reverse" => ReorderOp::Reverse,
            "swap" => ReorderOp::Swap,
            "sort" => ReorderOp::Sort(SortKind::Stable, None),
            "sort_by" => ReorderOp::SortBy(SortKind::Stable, None),
            "try_sort" => ReorderOp::Sort(SortKind::TryStable, None),
            "try_sort_by" => ReorderOp::SortBy(SortKind::TryStable, None),
            "sort_unstable" => ReorderOp::Sort(SortKind::Unstable, None),
            "sort_unstable_by" => ReorderOp::SortBy(SortKind::Unstable, None),
            _ => return Ok(None),
        };
        self.writable_expr(base)?;
        let elem = base.ty.element().unwrap();
        let mut values = vec![CheckedArgument {
            parameter: 0,
            acquisition: Acquisition::MutSpan,
            value: base.clone(),
        }];
        let indices = super::call::intrinsic_indices(
            args,
            match op {
                ReorderOp::Swap => &["i", "j"],
                ReorderOp::SortBy(..) => &["cmp"],
                _ => &[],
            },
        )?;
        match (op, args) {
            (ReorderOp::Reverse, []) => (),
            (ReorderOp::Swap, [_, _]) => {
                for (arg, index) in args.iter().zip(indices) {
                    values.push(self.argument(
                        &arg.value,
                        index + 1,
                        ParamIntent::Read,
                        Some(&Type::Int),
                    )?);
                }
            }
            (ReorderOp::Sort(..), []) => {
                if !elem.is_order_in(self.program(), &self.env.generics) {
                    return Err(invalid(span, "sort requires Order elements"));
                }
            }
            (ReorderOp::SortBy(..), [comparator]) => {
                let signature = Type::Callable(Box::new(CallableSignature {
                    effects: CallableEffects::default(),
                    abi: CallableAbi::Native,
                    owned: false,
                    mode: CallableMode::Serial,
                    params: vec![(ParamIntent::Read, elem.clone()); 2],
                    result: Type::Enum(self.program().builtins.ordering_enum, vec![]),
                }));
                values.push(self.argument(
                    &comparator.value,
                    1,
                    ParamIntent::Read,
                    Some(&signature),
                )?);
            }
            _ => return Err(invalid(span, "incorrect method arity")),
        }
        let result = match op {
            ReorderOp::Sort(SortKind::TryStable, _) | ReorderOp::SortBy(SortKind::TryStable, _) => {
                Type::result(
                    Type::Void,
                    Type::Enum(self.program().builtins.allocation_error_enum, vec![]),
                )
            }
            _ => Type::Void,
        };
        Ok(Some((
            result,
            C::Call(CallTarget::Builtin(BuiltinOp::SequenceReorder(op)), values),
        )))
    }
}
