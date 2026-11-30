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
    projections: BTreeSet<TypeVariable>,
    pub revision: usize,
}

impl Components {
    pub fn variable(&mut self, variable: TypeVariable) -> Ty {
        if let std::collections::btree_map::Entry::Vacant(entry) = self.bindings.entry(variable) {
            entry.insert(None);
            if matches!(
                variable,
                TypeVariable::Expression(_) | TypeVariable::Input(_)
            ) {
                self.producers.entry(variable).or_default();
            }
            self.revision += 1;
        }
        Ty::TypeVariable(variable)
    }

    pub fn application(&mut self, span: crate::source::Span, terms: Vec<Ty>) -> Result<()> {
        let mut pending = terms.iter().collect::<Vec<_>>();
        let mut inferred_arguments = false;
        while let Some(ty) = pending.pop() {
            match ty {
                Ty::TypeVariable(variable) => {
                    self.variable(*variable);
                    inferred_arguments |= matches!(
                        variable,
                        TypeVariable::TypeArgument(..) | TypeVariable::Call(..)
                    );
                }
                _ => pending.extend(ty.terms()),
            }
        }
        if inferred_arguments {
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
        ty.substitute_type_variables(&|variable| match &self.bindings[&variable] {
            Some(ty) => self.ty(ty),
            None => Ty::TypeVariable(variable),
        })
    }

    // Source calls consult earlier equations before registering their
    // current templates. A component not yet seen is still unresolved.
    pub fn preview(&self, ty: &Ty) -> Ty {
        ty.substitute_type_variables(&|variable| match self.bindings.get(&variable) {
            Some(Some(ty)) => self.ty(ty),
            _ => Ty::TypeVariable(variable),
        })
    }

    pub fn register_projection(&mut self, variable: TypeVariable) {
        assert!(
            self.has(variable),
            "projection belongs to a prepared application"
        );
        self.projections.insert(variable);
    }

    pub fn pending_projection(&self, variable: TypeVariable) -> bool {
        self.projections.contains(&variable) && self.bindings[&variable].is_none()
    }

    // A possible result whose equation is still open cannot vote for a
    // propagation shell. It might not return at all after input preparation.
    pub fn awaits_projection(&self, ty: &Ty) -> bool {
        let mut pending = vec![ty];
        let mut seen = BTreeSet::new();
        while let Some(ty) = pending.pop() {
            if let Ty::TypeVariable(variable) = ty {
                if !seen.insert(*variable) {
                    continue;
                }
                if self.pending_projection(*variable) {
                    return true;
                }
                if let Some(bound) = &self.bindings[variable] {
                    pending.push(bound);
                } else if let Some(producers) = self.producers.get(variable) {
                    pending.extend(producers);
                }
            } else {
                pending.extend(ty.terms());
            }
        }
        false
    }

    pub fn complete_projection(&mut self, variable: TypeVariable, ty: &Ty) -> Result<()> {
        if self.pending_projection(variable) {
            // Keep the origins from the selected equation, not a new template.
            self.bind_component(variable, ty, None)?;
        }
        Ok(())
    }

    pub fn bind(&mut self, variable: TypeVariable, ty: &Ty, function: usize) -> Result<()> {
        assert!(
            !self.pending_projection(variable),
            "projection requires its checked equation"
        );
        self.bind_component(variable, ty, Some(function))
    }

    pub fn bind_fixed(&mut self, variable: TypeVariable, ty: &Ty) -> Result<()> {
        assert!(
            !self.pending_projection(variable),
            "projection requires its checked equation"
        );
        self.bind_component(variable, ty, None)
    }

    fn bind_component(
        &mut self,
        variable: TypeVariable,
        ty: &Ty,
        freshen_in: Option<usize>,
    ) -> Result<()> {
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
            let ty = if let Some(function) = freshen_in.filter(|_| variable.component()) {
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
            Ty::Reference { referent, .. } | Ty::List(referent) | Ty::Slice(referent) => {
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
                    TypeVariable::Result(_, false) => "Result success component",
                    TypeVariable::Result(_, true) => "Result error component",
                    TypeVariable::Expression(_) | TypeVariable::Pattern(_, _) => "expression",
                    TypeVariable::Input(_) => "input result",
                    TypeVariable::Payload(_) => "pattern payload",
                    TypeVariable::Case(_) => "contextual enum",
                    TypeVariable::TypeArgument(_, _) => {
                        return Err(Diagnostic::new(
                            variable.span(),
                            "T001",
                            "cannot infer this type argument; write it explicitly or add a type annotation",
                        ));
                    }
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
