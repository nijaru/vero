//! Local component holes carry type shape, never ownership or loan evidence.
//! Numeric selection and path-local origin validation retain their own owners.
use crate::{
    ir::{Ty, TypeVariable, origins::Origin},
    source::{Diagnostic, Result},
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(super) struct Components {
    bindings: BTreeMap<TypeVariable, Option<Ty>>,
    // Potential result types are hints, not evidence that an edge returns.
    producers: BTreeMap<TypeVariable, BTreeSet<Ty>>,
    applications: BTreeMap<crate::source::Span, Vec<Ty>>,
    pub revision: usize,
}

impl Components {
    pub fn variable(&mut self, variable: TypeVariable) -> Ty {
        if let std::collections::btree_map::Entry::Vacant(entry) = self.bindings.entry(variable) {
            entry.insert(None);
            if matches!(variable, TypeVariable::Expression(_)) {
                self.producers.entry(variable).or_default();
            }
            self.revision += 1;
        }
        Ty::TypeVariable(variable)
    }

    pub fn application(&mut self, span: crate::source::Span, terms: Vec<Ty>) -> Result<()> {
        let mut pending = terms.iter().collect::<Vec<_>>();
        let mut alias = false;
        while let Some(ty) = pending.pop() {
            match ty {
                Ty::TypeVariable(variable) => {
                    self.variable(*variable);
                    alias |= matches!(variable, TypeVariable::Alias(..) | TypeVariable::Call(..));
                }
                _ => pending.extend(ty.terms()),
            }
        }
        if alias {
            self.applications.insert(span, terms);
        }
        self.check_applications()
    }

    // Count linked terms without materializing them. An inferred replacement
    // can multiply at alias occurrences just like a written type argument.
    fn check_applications(&self) -> Result<()> {
        for (&span, terms) in &self.applications {
            let mut pending = terms.iter().collect::<Vec<_>>();
            let mut count = 0;
            while let Some(ty) = pending.pop() {
                if let Ty::TypeVariable(variable) = ty
                    && let Some(ty) = &self.bindings[variable]
                {
                    pending.push(ty);
                    continue;
                }
                count += 1;
                if count > crate::check::aliases::MAX_EXPANDED_NODES {
                    return Err(crate::check::aliases::size_limit(span));
                }
                pending.extend(ty.terms());
            }
        }
        Ok(())
    }

    pub fn provisional_result(&self, variable: TypeVariable) -> bool {
        matches!(self.ty(&Ty::TypeVariable(variable)), Ty::TypeVariable(root) if self.producers.contains_key(&root))
    }

    pub fn producer(&mut self, variable: TypeVariable, source: Ty) {
        if let Ty::TypeVariable(root) = self.ty(&Ty::TypeVariable(variable))
            && self.producers.entry(root).or_default().insert(source)
        {
            self.revision += 1;
        }
    }

    pub fn producer_shapes(&self, variable: TypeVariable) -> Vec<Ty> {
        let Ty::TypeVariable(root) = self.ty(&Ty::TypeVariable(variable)) else {
            unreachable!("producer shapes belong to an unresolved computed result")
        };
        self.producers[&root].iter().cloned().collect()
    }

    pub fn has(&self, variable: TypeVariable) -> bool {
        self.bindings.contains_key(&variable)
    }

    pub fn ty(&self, ty: &Ty) -> Ty {
        match ty {
            Ty::TypeVariable(variable) => match &self.bindings[variable] {
                Some(ty) => self.ty(ty),
                None => ty.clone(),
            },
            Ty::Reference {
                origin,
                access,
                referent,
            } => Ty::Reference {
                origin: *origin,
                access: *access,
                referent: Box::new(self.ty(referent)),
            },
            Ty::FunctionPointer(params, result) => Ty::FunctionPointer(
                params.iter().map(|ty| self.ty(ty)).collect(),
                Box::new(self.ty(result)),
            ),
            Ty::List(item) => Ty::List(Box::new(self.ty(item))),
            Ty::Result(ok, error) => Ty::Result(Box::new(self.ty(ok)), Box::new(self.ty(error))),
            Ty::Record(id, arguments) => Ty::Record(*id, self.arguments(arguments)),
            Ty::Enum(id, arguments) => Ty::Enum(*id, self.arguments(arguments)),
            _ => ty.clone(),
        }
    }

    fn arguments(
        &self,
        arguments: &[crate::ir::parameters::Argument],
    ) -> Vec<crate::ir::parameters::Argument> {
        arguments
            .iter()
            .map(|argument| match argument {
                crate::ir::parameters::Argument::Type(ty) => {
                    crate::ir::parameters::Argument::Type(self.ty(ty))
                }
                crate::ir::parameters::Argument::Origin(origin) => {
                    crate::ir::parameters::Argument::Origin(*origin)
                }
            })
            .collect()
    }

    pub fn bind(&mut self, variable: TypeVariable, ty: &Ty, function: usize) -> Result<()> {
        assert!(
            self.bindings[&variable].is_none(),
            "bind a resolved representative"
        );
        if ty == &Ty::TypeVariable(variable) {
            return Ok(());
        }
        if let Ty::TypeVariable(other) = ty {
            let (from, to) = if variable < *other {
                (*other, variable)
            } else {
                (variable, *other)
            };
            self.bindings.insert(from, Some(Ty::TypeVariable(to)));
            // A generic component representative must not erase the pending
            // producer of a computed result unified with it.
            if let Some(producers) = self.producers.remove(&from) {
                self.producers.entry(to).or_default().extend(producers);
            }
        } else {
            if Self::contains(ty, variable) {
                return Err(Diagnostic::new(
                    variable.span(),
                    "T001",
                    "local constraints require an infinite type",
                ));
            }
            self.producers.remove(&variable);
            // A missing component has no rigid origin supplied by its syntax.
            // Give its inferred shape fresh origins; operational checking must
            // still validate every supplier, and anchor invariant applications.
            let ty = if variable.component() {
                let origins = crate::check::types::embedded_origins(ty)
                    .into_iter()
                    .collect::<BTreeSet<_>>();
                let substitutions = origins
                    .into_iter()
                    .enumerate()
                    .map(|(index, origin)| (origin, Origin::component(function, variable, index)))
                    .collect::<BTreeMap<_, _>>();
                ty.substitute_embedded_origins(&|origin| substitutions[&origin])
            } else {
                ty.clone()
            };
            self.bindings.insert(variable, Some(ty));
        }
        self.revision += 1;
        self.check_applications()
    }

    fn contains(ty: &Ty, variable: TypeVariable) -> bool {
        match ty {
            Ty::TypeVariable(other) => *other == variable,
            Ty::Reference { referent, .. } | Ty::List(referent) => {
                Self::contains(referent, variable)
            }
            Ty::Result(ok, error) => {
                Self::contains(ok, variable) || Self::contains(error, variable)
            }
            _ => ty.terms().any(|child| Self::contains(child, variable)),
        }
    }

    pub fn finalize(&self) -> Result<()> {
        for (&variable, binding) in &self.bindings {
            if binding.is_none() {
                let component = match variable {
                    TypeVariable::List(_) => "List element",
                    TypeVariable::Result(_, false) => "Result success component",
                    TypeVariable::Result(_, true) => "Result error component",
                    TypeVariable::Expression(_) | TypeVariable::Pattern(_, _) => "expression",
                    TypeVariable::Payload(_) => "pattern payload",
                    TypeVariable::Case(_) => "contextual enum",
                    TypeVariable::Alias(_, _) => "alias argument",
                    TypeVariable::Call(_, _) => "function type argument",
                };
                return Err(Diagnostic::new(
                    variable.span(),
                    "T001",
                    format!("cannot infer {component} type; add a type annotation"),
                ));
            }
        }
        Ok(())
    }
}
