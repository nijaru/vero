use super::FunctionChecker;
use crate::ast;
use crate::ir::{
    Call, Expr, ExprKind, Passing, Ty,
    loans::{Access, Site, Target},
    origins::Origin,
};
use crate::source::{Diagnostic, Result, Span};

impl FunctionChecker<'_> {
    pub(super) fn function_call(
        &mut self,
        id: usize,
        args: &[ast::Expr],
        span: Span,
    ) -> Result<Expr> {
        let signature = self.program.signatures[id].clone();
        if signature.params.len() != args.len() {
            return Err(Diagnostic::new(
                span,
                "T001",
                format!(
                    "{} expects {} argument(s), found {}",
                    signature.name,
                    signature.params.len(),
                    args.len()
                ),
            ));
        }
        let mut origins = (0..signature.origins.len())
            .map(|index| {
                let parameter = Origin::Parameter {
                    function: id,
                    index,
                };
                if signature.bounds.outlives(parameter, Origin::Static) {
                    Origin::Static
                } else {
                    Origin::inferred(self.function, span, index)
                }
            })
            .collect::<Vec<_>>();
        let base = self.active_arguments.len();
        let mut values = Vec::new();
        let mut passes = Vec::new();
        for (syntax, parameter) in args.iter().zip(&signature.params) {
            let value = if parameter.ty.borrow().is_some() {
                self.expr(syntax, None)?
            } else {
                self.expr(syntax, Some(&parameter.ty))?
            };
            if parameter.passing == Passing::Exclusive
                && value.ty != Ty::Never
                && let (Some((Origin::Parameter { function, index }, _)), Some((actual, _))) =
                    (parameter.ty.borrow(), value.ty.borrow())
            {
                assert_eq!(function, id);
                let bound = origins[index];
                if matches!(bound, Origin::Inferred { .. }) {
                    origins[index] = actual;
                } else if !matches!(actual, Origin::Inferred { .. })
                    && !(self.program.signatures[self.function]
                        .bounds
                        .outlives(actual, bound)
                        && self.program.signatures[self.function]
                            .bounds
                            .outlives(bound, actual))
                {
                    return Err(Diagnostic::new(
                        value.span,
                        "B003",
                        "mutable descriptor storage requires invariant origins",
                    ));
                }
            }
            let value = self.argument(value, parameter.passing)?;
            values.push(value);
            passes.push(parameter.passing);
        }
        let substitute = |origin| match origin {
            Origin::Parameter { function, index } if function == id => origins[index],
            other => other,
        };
        let values = signature
            .params
            .iter()
            .zip(values)
            .map(|(parameter, value)| {
                if let Some((incoming, _)) = parameter.ty.borrow() {
                    let requirements =
                        std::iter::once(Origin::Static).chain((0..origins.len()).map(|index| {
                            Origin::Parameter {
                                function: id,
                                index,
                            }
                        }));
                    for required in requirements {
                        let actual = substitute(required);
                        if !matches!(actual, Origin::Inferred { .. })
                            && signature.bounds.outlives(incoming, required)
                            && !self.valid_origin(&value.borrow_ids, actual)
                            && value.ty != Ty::Never
                        {
                            return Err(Diagnostic::new(
                                value.span,
                                "B003",
                                "argument does not satisfy the declared origin bounds",
                            ));
                        }
                    }
                    self.coerce(value, &parameter.ty.substitute(&substitute))
                } else {
                    Ok(value)
                }
            })
            .collect::<crate::source::Result<Vec<_>>>()?;
        let candidates = |origin: Origin, access: Access, output: &Ty| -> Vec<_> {
            signature
                .params
                .iter()
                .zip(&values)
                .filter_map(|(parameter, value)| {
                    let (incoming, capability) = parameter.ty.borrow()?;
                    (signature.bounds.outlives(incoming, origin)
                        && (access == Access::Shared
                            || (capability == Access::Exclusive
                                && parameter.passing != Passing::Shared))
                        && self.can_lend(&parameter.ty, output))
                    .then_some(value.borrow_ids.as_slice())
                })
                .flatten()
                .copied()
                .collect()
        };
        let mut stored = Vec::new();
        // Shared descriptor slots may be replaced and retain all candidates.
        // Borrowed exclusive descriptor slots cannot be replaced in this
        // subset, so their existing capability remains the output's parent.
        for (parameter, value) in signature.params.iter().zip(&values) {
            if parameter.passing == Passing::Exclusive
                && let Some((origin, Access::Shared)) = parameter.ty.borrow()
                && let Some(local) = value.place.as_ref().and_then(crate::ir::Place::local)
            {
                stored.push((local, candidates(origin, Access::Shared, &parameter.ty)));
            }
        }
        let output = signature
            .result
            .borrow()
            .map(|(origin, access)| (access, candidates(origin, access, &signature.result)));
        let stored = stored
            .into_iter()
            .map(|(local, parents)| {
                let access = self.locals[local].ty.borrow().expect("descriptor origin").1;
                let target = if parents.is_empty() {
                    Some(Target::Static)
                } else {
                    None
                };
                let root = self
                    .loans
                    .issue(Site::Stored(span, local), access, target, parents);
                (local, vec![root])
            })
            .collect::<Vec<_>>();

        let output = output.map(|(access, parents)| {
            let target = if parents.is_empty() {
                Some(Target::Static)
            } else {
                None
            };
            self.loans
                .issue(Site::Output(span), access, target, parents)
        });
        for (local, roots) in stored {
            let state = self
                .states
                .get_mut(&local)
                .expect("initialized mutable descriptor");
            state.borrow_ids.extend(roots);
            state.borrow_ids.sort();
            state.borrow_ids.dedup();
        }
        self.active_arguments.truncate(base);
        let mut invocation = self.invocation(
            Call::Function(id),
            values,
            passes,
            signature.result.substitute(&substitute),
            span,
        );
        if let ExprKind::Call {
            origins: actual, ..
        } = &mut invocation.kind
        {
            *actual = origins;
        }
        if invocation.ty.borrow().is_some()
            && let Some(root) = output
        {
            invocation.borrow_ids.push(root);
        }
        Ok(invocation)
    }

    fn can_lend(&self, input: &Ty, output: &Ty) -> bool {
        let wanted = match output {
            Ty::View(_) => &Ty::Bytes,
            Ty::Reference { referent, .. } => referent.as_ref(),
            _ => return false,
        };
        let mut pending = match input {
            Ty::View(_) => return matches!(output, Ty::View(_)),
            Ty::Reference { referent, .. } => vec![referent.as_ref()],
            _ => return false,
        };
        let mut seen = std::collections::BTreeSet::new();
        while let Some(ty) = pending.pop() {
            if ty == wanted {
                return true;
            }
            match ty {
                Ty::Record(id) if seen.insert((false, *id)) => {
                    pending.extend(self.program.records[*id].fields.iter().map(|(_, ty)| ty))
                }
                Ty::Enum(id) if seen.insert((true, *id)) => pending.extend(
                    self.program.enums[*id]
                        .variants
                        .iter()
                        .filter_map(|(_, ty)| ty.as_ref()),
                ),
                Ty::List(item) => pending.push(item),
                Ty::Result(ok, error) => {
                    pending.push(ok);
                    pending.push(error);
                }
                _ => {}
            }
        }
        false
    }
}
