use super::FunctionChecker;
use crate::ast;
use crate::ir::{
    Call, Expr, ExprKind, Passing, Ty,
    loans::{Access, Site, Target},
    origins::{Origin, Owner},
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
                    owner: Owner::Function(id),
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
            let contextual = parameter.ty.substitute(&|origin| match origin {
                Origin::Parameter {
                    owner: Owner::Function(function),
                    index,
                } if function == id => origins[index],
                other => other,
            });
            let value = self.expr(
                syntax,
                if parameter.ty.borrow().is_some() {
                    None
                } else {
                    Some(&contextual)
                },
            )?;
            let actual = &value.ty;
            if parameter.passing == Passing::Exclusive
                || matches!(parameter.ty, Ty::List(_) | Ty::Result(..))
            {
                for (path, leaf) in self.program.borrow_components(&parameter.ty) {
                    let Some((_, actual_leaf)) = self
                        .program
                        .borrow_components(actual)
                        .into_iter()
                        .find(|(component, _)| component == &path)
                    else {
                        continue;
                    };
                    if let Origin::Parameter {
                        owner: Owner::Function(function),
                        index,
                    } = leaf.borrow().expect("borrow component").0
                    {
                        assert_eq!(function, id);
                        let actual = actual_leaf.borrow().expect("matching borrow component").0;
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
                                "borrow-containing applications require invariant origins",
                            ));
                        }
                    }
                }
            }
            let value = self.argument(value, parameter.passing)?;
            values.push(value);
            passes.push(parameter.passing);
        }
        let substitute = |origin| match origin {
            Origin::Parameter {
                owner: Owner::Function(function),
                index,
            } if function == id => origins[index],
            other => other,
        };
        let values = signature
            .params
            .iter()
            .zip(values)
            .map(|(parameter, value)| {
                for (path, leaf) in self.program.borrow_components(&parameter.ty) {
                    let incoming = leaf.borrow().expect("borrow component").0;
                    let requirements =
                        std::iter::once(Origin::Static).chain((0..origins.len()).map(|index| {
                            Origin::Parameter {
                                owner: Owner::Function(id),
                                index,
                            }
                        }));
                    for required in requirements {
                        let actual = substitute(required);
                        let roots = value.borrowing.at(&path);
                        if !matches!(actual, Origin::Inferred { .. })
                            && signature.bounds.outlives(incoming, required)
                            && !roots.is_empty()
                            && !self.valid_origin(roots, actual)
                            && value.ty != Ty::Never
                        {
                            return Err(Diagnostic::new(
                                value.span,
                                "B003",
                                "argument does not satisfy the declared origin bounds",
                            ));
                        }
                    }
                }
                self.coerce(value, &parameter.ty.substitute(&substitute))
            })
            .collect::<crate::source::Result<Vec<_>>>()?;
        let candidates = |origin: Origin, access: Access, output: &Ty| -> Vec<_> {
            let mut parents = vec![];
            for (parameter, value) in signature.params.iter().zip(&values) {
                for (path, leaf) in self.program.borrow_components(&parameter.ty) {
                    let (incoming, capability) = leaf.borrow().expect("borrow component");
                    if signature.bounds.outlives(incoming, origin)
                        && (access == Access::Shared
                            || (capability == Access::Exclusive
                                && parameter.passing != Passing::Shared))
                        && self.can_lend(&leaf, output)
                    {
                        parents.extend_from_slice(value.borrowing.at(&path));
                    }
                }
            }
            parents
        };
        let mut stored = vec![];
        for (parameter, value) in signature.params.iter().zip(&values) {
            if parameter.passing == Passing::Exclusive
                && let Some(holder) = value.place.as_ref().and_then(crate::ir::Place::holder)
            {
                for (index, (path, leaf)) in self
                    .program
                    .borrow_components(&parameter.ty)
                    .into_iter()
                    .enumerate()
                {
                    let (origin, access) = leaf.borrow().expect("borrow component");
                    // Exclusive descriptor slots remain immutable at this boundary.
                    if access == Access::Shared {
                        stored.push((
                            holder.clone(),
                            index,
                            path,
                            candidates(origin, access, &leaf),
                        ));
                    }
                }
            }
        }
        let output = self
            .program
            .borrow_components(&signature.result)
            .into_iter()
            .map(|(path, leaf)| {
                let (origin, access) = leaf.borrow().expect("borrow component");
                (path, access, candidates(origin, access, &leaf))
            })
            .collect::<Vec<_>>();
        let returning = values.iter().all(|value| value.ty != Ty::Never);
        if returning
            && stored
                .iter()
                .any(|(_, _, _, parents)| self.loans.temporary(parents.iter().copied()))
        {
            return Err(Diagnostic::new(
                span,
                "B003",
                "writable storage cannot retain a temporary owner; bind the owner first",
            ));
        }
        let stored = stored
            .into_iter()
            .map(|(holder, index, path, parents)| {
                let target = parents.is_empty().then_some(Target::Static);
                let root = self.loans.issue(
                    Site::Stored(span, holder.local, index),
                    Access::Shared,
                    target,
                    parents,
                );
                (holder, path, root)
            })
            .collect::<Vec<_>>();
        let output = output
            .into_iter()
            .enumerate()
            .map(|(index, (path, access, parents))| {
                let target = parents.is_empty().then_some(Target::Static);
                let root = self
                    .loans
                    .issue(Site::Output(span, index), access, target, parents);
                (path, root)
            })
            .collect::<Vec<_>>();
        if returning {
            for (holder, path, root) in stored {
                let mut component = holder.component;
                component.extend(path);
                self.states
                    .get_mut(&holder.local)
                    .expect("initialized mutable storage")
                    .borrowing
                    .insert(component, [root]);
            }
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
        if invocation.ty != Ty::Never {
            for (path, root) in output {
                invocation.borrowing.insert(path, [root]);
            }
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
            Ty::Reference { referent, .. } => vec![referent.as_ref().clone()],
            _ => return false,
        };
        let mut seen = std::collections::BTreeSet::new();
        while let Some(ty) = pending.pop() {
            if &ty == wanted {
                return true;
            }
            match ty {
                Ty::Record(id, args) if seen.insert((Owner::Record(id), args.clone())) => {
                    let ty = Ty::Record(id, args);
                    pending.extend(
                        (0..self.program.records[id].fields.len())
                            .map(|field| self.program.field_type(&ty, field)),
                    );
                }
                Ty::Enum(id, args) if seen.insert((Owner::Enum(id), args.clone())) => {
                    let ty = Ty::Enum(id, args);
                    pending.extend(
                        (0..self.program.enums[id].variants.len())
                            .filter_map(|variant| self.program.variant_type(&ty, variant)),
                    );
                }
                Ty::List(item) => pending.push(*item),
                Ty::Result(ok, error) => {
                    pending.push(*ok);
                    pending.push(*error);
                }
                _ => {}
            }
        }
        false
    }
}
