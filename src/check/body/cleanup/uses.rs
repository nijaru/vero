//! Implicit header calls at initialized owned cleanup positions.
//!
//! Runtime cleanup of builtins and plain descriptors needs no header call.
use super::{FunctionChecker, Owner};
use crate::{ir::Ty, source::Span};

impl FunctionChecker<'_> {
    pub(in crate::check::body) fn cleanup_storage(
        &mut self,
        place: &crate::ir::Place,
        owner: &Owner,
        path: &[crate::ir::borrowing::Component],
        span: Span,
    ) -> crate::source::Result<()> {
        use crate::ir::PlaceRoot;
        let root = match owner {
            Owner::Local(id) => {
                assert!(
                    !self.locals[*id]
                        .parameter
                        .is_some_and(crate::ir::Passing::borrowed),
                    "cleanup cannot own caller storage"
                );
                PlaceRoot::Local(*id)
            }
            Owner::Temporary(source) => PlaceRoot::Temporary(*source),
        };
        assert_eq!(place.root, root, "cleanup owns this exact storage root");
        assert_eq!(place.fields, path, "cleanup owns this exact subtree");
        self.available(place, span)?;
        // The initialized owner's cleanup authority is independent of binding
        // writability. It does not change any descriptor's referent authority.
        self.conflict(place, true, span)
    }

    pub(in crate::check::body) fn cleanup_owner(
        &mut self,
        owner: &Owner,
        exit: Span,
    ) -> crate::source::Result<()> {
        use crate::ir::{Place, PlaceRoot, borrowing::Component};
        let (root, ty) = match owner {
            Owner::Local(id) => {
                let Some(state) = self.states.get(id) else {
                    unreachable!("registered local owner");
                };
                if !state.alive || state.moved {
                    return Ok(());
                }
                (PlaceRoot::Local(*id), self.locals[*id].ty.clone())
            }
            Owner::Temporary(span) => {
                let Some(value) = self.temporary_contents.get(span) else {
                    // An affine transfer disabled this source slot.
                    return Ok(());
                };
                (PlaceRoot::Temporary(*span), value.ty.clone())
            }
        };
        let mut pending = vec![(vec![], self.inference.ty(&ty))];
        let mut hooks = std::collections::BTreeMap::new();
        while let Some((path, ty)) = pending.pop() {
            if !has_hooks(self.program, &ty, &mut hooks) || !self.program.inhabited(&ty) {
                continue;
            }
            let place = Place {
                root: root.clone(),
                fields: path.clone(),
            };
            if let Some(function) = self.program.destructor(&ty) {
                self.cleanup_hook(function, &ty, &place, owner, exit)?;
            }
            // Hooks run before automatic children. Push in reverse so the
            // finite schema is inspected in declaration/index order.
            let children = match &ty {
                Ty::Record(id, _) => (0..self.program.records[*id].fields.len())
                    .map(|field| (Component::Field(field), self.program.field_type(&ty, field)))
                    .collect::<Vec<_>>(),
                Ty::Enum(id, _) => (0..self.program.enums[*id].variants.len())
                    .filter_map(|variant| {
                        self.program
                            .variant_type(&ty, variant)
                            .map(|payload| (Component::Variant(variant), payload))
                    })
                    .collect(),
                Ty::Result(ok, error) => vec![
                    (Component::Variant(0), *ok.clone()),
                    (Component::Variant(1), *error.clone()),
                ],
                Ty::List(item) => vec![(Component::Element, *item.clone())],
                _ => vec![],
            };
            for (component, child) in children.into_iter().rev() {
                let mut nested = path.clone();
                nested.push(component);
                pending.push((nested, child));
            }
        }
        Ok(())
    }

    fn cleanup_hook(
        &mut self,
        function: usize,
        ty: &Ty,
        place: &crate::ir::Place,
        owner: &Owner,
        exit: Span,
    ) -> crate::source::Result<()> {
        use crate::ir::{
            Passing,
            capabilities::CallSite,
            origins::{Origin, Owner as OriginOwner},
        };
        let target = self
            .program
            .implementation_target(function)
            .expect("checked Drop target");
        let arguments = match ty {
            Ty::Record(_, arguments) | Ty::Enum(_, arguments) => arguments,
            _ => unreachable!("nominal destructor"),
        };
        let parameters = match &target {
            Ty::Record(_, parameters) | Ty::Enum(_, parameters) => parameters,
            _ => unreachable!("nominal Drop target"),
        };
        assert_eq!(
            parameters.len(),
            arguments.len(),
            "Drop target origin arity"
        );
        let mut origins = vec![None; self.program.signatures[function].origins.len()];
        // Universal Drop headers cover every binder once, including phantom
        // binders and permutations of nominal origin arguments.
        for (&parameter, &argument) in parameters.iter().zip(arguments) {
            let Origin::Parameter {
                owner: OriginOwner::Function(id),
                index,
            } = parameter
            else {
                unreachable!("universal Drop origin binder");
            };
            assert_eq!(id, function, "Drop function origin namespace");
            assert!(
                origins[index].replace(argument).is_none(),
                "unique Drop origin binder"
            );
        }
        let origins = origins
            .into_iter()
            .map(|origin| origin.expect("complete Drop origin vector"))
            .collect::<Vec<_>>();
        let instantiated = target.substitute(&|origin| match origin {
            Origin::Parameter {
                owner: OriginOwner::Function(id),
                index,
            } if id == function => origins[index],
            other => other,
        });
        assert_eq!(
            self.inference.ty(&instantiated),
            self.inference.ty(ty),
            "exact cleanup target type"
        );
        let site = CallSite::Cleanup {
            exit,
            owner: owner.clone(),
            path: place.fields.clone(),
        };
        let borrowing = self.contents(place, ty, exit);
        let operand = super::super::inputs::Operand {
            ty,
            borrowing: &borrowing,
            place: Some(place),
            span: exit,
        };
        let base = self.active_arguments.len();
        self.prepare_argument(operand, Passing::Exclusive, &site)?;
        let result = self.function_effects(function, &origins, &[operand], &site)?;
        self.active_arguments.truncate(base);
        assert!(
            result.is_empty(),
            "Drop returns Unit without borrowed output"
        );
        Ok(())
    }
}

// Origin arguments do not change whether the owned nominal schema contains a
// hook. Memoize declaration identities so builtin-only shared DAGs stay shared.
fn has_hooks(
    program: &crate::ir::CheckedProgram,
    ty: &Ty,
    memo: &mut std::collections::BTreeMap<crate::ir::origins::Owner, bool>,
) -> bool {
    use crate::ir::origins::Owner;
    let owner = match ty {
        Ty::Record(id, _) => Owner::Record(*id),
        Ty::Enum(id, _) => Owner::Enum(*id),
        Ty::List(item) => return has_hooks(program, item, memo),
        Ty::Result(ok, error) => {
            return has_hooks(program, ok, memo) || has_hooks(program, error, memo);
        }
        _ => return false,
    };
    if let Some(&contains) = memo.get(&owner) {
        return contains;
    }
    let contains = program.destructor(ty).is_some()
        || match owner {
            Owner::Record(id) => program.records[id]
                .fields
                .iter()
                .any(|field| has_hooks(program, &field.ty, memo)),
            Owner::Enum(id) => program.enums[id]
                .variants
                .iter()
                .filter_map(|(_, payload)| payload.as_ref())
                .any(|payload| has_hooks(program, payload, memo)),
            _ => unreachable!("nominal cleanup schema"),
        };
    memo.insert(owner, contains);
    contains
}
