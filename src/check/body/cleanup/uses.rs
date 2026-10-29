//! Implicit header uses of initialized storage, before destruction.
//!
//! Scope cleanup owns its exact root. Replacement inherits ordinary exclusive
//! access to its destination; it never acquires ownership of caller storage.
mod members;

use super::{FunctionChecker, Owner};
use crate::{
    ir::{
        Place, PlaceRoot, Ty, borrowing::Component, capabilities::CallSite,
        cleanup::Contents as DestructionContents,
    },
    source::{Result, Span},
};

enum Destruction<'a> {
    Cleanup {
        owner: &'a Owner,
        exit: Span,
    },
    Replacement {
        assignment: Span,
    },
    Member {
        scope: &'a crate::ir::capabilities::MemberScope,
    },
}

impl Destruction<'_> {
    fn site(&self, path: Vec<Component>) -> CallSite {
        match self {
            Self::Member { scope } => CallSite::Member {
                scope: Box::new((*scope).clone()),
                path,
            },
            Self::Cleanup { owner, exit } => CallSite::Cleanup {
                exit: *exit,
                owner: (*owner).clone(),
                path,
            },
            Self::Replacement { assignment } => CallSite::Replacement {
                assignment: *assignment,
                path,
            },
        }
    }
}

impl FunctionChecker<'_> {
    pub(in crate::check::body) fn destruction_storage(
        &mut self,
        place: &Place,
        site: &CallSite,
    ) -> Result<()> {
        let span = site.span();
        match site {
            CallSite::Cleanup { owner, path, .. } => {
                let root = match owner {
                    Owner::Local(id) => PlaceRoot::Local(*id),
                    Owner::Temporary(source) => PlaceRoot::Temporary(*source),
                };
                assert_eq!(place.root, root, "cleanup owns this exact storage root");
                assert_eq!(place.fields, *path, "cleanup owns this exact subtree");
                self.available(place, span)?;
                // Scope ownership is independent of binding writability. It
                // cannot repair a descriptor's referent authority.
                self.conflict(place, true, span)
            }
            CallSite::Replacement { path, .. } => {
                assert!(
                    place.fields.ends_with(path),
                    "replacement uses a subtree of its destination"
                );
                let destination = Place {
                    root: place.root.clone(),
                    fields: place.fields[..place.fields.len() - path.len()].to_vec(),
                };
                // Check ordinary rights at the source destination, not at a
                // generated Element projection. Destroying a whole List visits
                // its elements; this does not make at() a writable source place.
                self.writable(&destination, span)
            }
            CallSite::Member { scope, path } => {
                assert_eq!(
                    place.root,
                    PlaceRoot::Member(scope.clone()),
                    "cleanup owns its bound member"
                );
                assert_eq!(place.fields, *path, "member-relative cleanup path");
                self.available(place, span)?;
                self.conflict(place, true, span)
            }
            CallSite::Source(_) => unreachable!("implicit destruction site"),
        }
    }

    pub(in crate::check::body) fn cleanup_owner(
        &mut self,
        owner: &Owner,
        exit: Span,
    ) -> Result<()> {
        let (root, ty) = match owner {
            Owner::Local(id) => {
                let state = self.states.get(id).expect("registered local owner");
                if !state.may_own(*id, &self.capabilities) {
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
        self.destruction_of_initialized(
            &Place {
                root,
                fields: vec![],
            },
            &ty,
            Destruction::Cleanup { owner, exit },
        )
    }

    pub(in crate::check::body) fn replacement_uses(
        &mut self,
        destination: &Place,
        ty: &Ty,
        assignment: Span,
    ) -> Result<()> {
        // Whole-local reinitialization has no displaced initialized value.
        // A partial destination's parent was checked before reaching this use.
        if destination.fields.is_empty()
            && let Some(local) = destination.local()
            && !self.capabilities.initialization(local).may_be_initialized()
        {
            return Ok(());
        }
        self.destruction_of_initialized(destination, ty, Destruction::Replacement { assignment })
    }

    fn destruction_of_initialized(
        &mut self,
        destination: &Place,
        ty: &Ty,
        destruction: Destruction<'_>,
    ) -> Result<()> {
        let conditional = destination.local().filter(|local| {
            destination.fields.is_empty()
                && self.capabilities.initialization(*local)
                    == super::super::Initialization::Conditional
        });
        let Some(local) = conditional else {
            return self.destruction_uses(destination, ty, destruction);
        };
        // Availability is needed only in the initialized alternative. Never
        // turn possible ownership into an ordinary readable source place, or
        // apply destructor writes on the alternative where no value remains.
        let span = destruction.site(vec![]).span();
        let before = self.snapshot();
        assert!(
            self.capabilities.restrict_initialized(local, true),
            "feasible initialized alternative"
        );
        if let Err(error) = self.destruction_uses(destination, ty, destruction) {
            self.restore(before);
            return Err(error);
        }
        self.capabilities.set_initialized(local, false);
        let destroyed = self.snapshot();
        self.restore(before.clone());
        assert!(
            self.capabilities.restrict_initialized(local, false),
            "feasible absent alternative"
        );
        let absent = self.snapshot();
        self.join(&before, &[destroyed, absent], span, &[], None);
        Ok(())
    }

    fn destruction_uses(
        &mut self,
        destination: &Place,
        ty: &Ty,
        destruction: Destruction<'_>,
    ) -> Result<()> {
        enum Visit {
            Enter(Vec<Component>, Ty),
            Leave((crate::check::methods::Owner, Option<Ty>)),
            Sum {
                place: Place,
                remaining: Vec<(usize, Option<Ty>)>,
                before: Box<super::super::memory::Snapshot>,
                paths: Vec<super::super::memory::Snapshot>,
            },
            FinishedSum {
                place: Place,
                remaining: Vec<(usize, Option<Ty>)>,
                before: Box<super::super::memory::Snapshot>,
                paths: Vec<super::super::memory::Snapshot>,
            },
        }
        let ty = self.inference.ty(ty);
        if !self.program.has_drop_hook(&ty) || !self.program.inhabited(&ty) {
            return Ok(());
        }
        // Whole-root entitlement covers every indirect descendant, including
        // occurrences folded at a borrow-free recursive edge.
        self.destruction_storage(destination, &destruction.site(vec![]))?;
        let mut pending = vec![Visit::Enter(vec![], ty)];
        let mut active = std::collections::BTreeSet::new();
        while let Some(visit) = pending.pop() {
            let (path, ty) = match visit {
                Visit::Enter(path, ty) => (path, ty),
                Visit::Leave(schema) => {
                    active.remove(&schema);
                    continue;
                }
                Visit::FinishedSum {
                    place,
                    remaining,
                    before,
                    mut paths,
                } => {
                    paths.push(self.snapshot());
                    pending.push(Visit::Sum {
                        place,
                        remaining,
                        before,
                        paths,
                    });
                    continue;
                }
                Visit::Sum {
                    place,
                    mut remaining,
                    before,
                    paths,
                } => {
                    if let Some((tag, payload)) = remaining.pop() {
                        self.restore((*before).clone());
                        self.select_variant(&place, Component::Variant(tag));
                        let mut path = place.fields[destination.fields.len()..].to_vec();
                        path.push(Component::Variant(tag));
                        pending.push(Visit::FinishedSum {
                            place,
                            remaining,
                            before,
                            paths,
                        });
                        if let Some(payload) = payload {
                            pending.push(Visit::Enter(path, payload));
                        }
                    } else {
                        self.join(&before, &paths, destruction.site(vec![]).span(), &[], None);
                    }
                    continue;
                }
            };
            if !self.program.has_drop_hook(&ty) || !self.program.inhabited(&ty) {
                continue;
            }
            let mut place = destination.clone();
            place.fields.extend_from_slice(&path);
            let contents = self.contents(&place, &ty, destruction.site(path.clone()).span());
            if let Some(contracts) = contents.vacancy(&[]) {
                use crate::check::authority::{
                    Access, Requirement,
                    proof::{Fact, Proof},
                };
                let permission = contracts.iter().fold(Proof::yes(), |proof, contract| {
                    proof.and(&Proof::fact(Fact::Family(contract.clone())))
                });
                self.proofs.accesses.push(Access {
                    kind: Requirement::Family,
                    permission,
                    span: destruction.site(path).span(),
                });
                // No owned occurrence means no hook effects. Keep the checked
                // family obligation without inferring a public variant tag.
                continue;
            }
            if let Ty::Parameter(parameter) = ty {
                self.destruction_family(&place, parameter, &destruction.site(path))?;
                continue;
            }
            if let Some(nominal) = crate::check::methods::owner(&ty) {
                // Borrowed schemas distinguish shrinking finite instances such
                // as Wrap[Wrap[Line]] from a true recursive type. Borrow-free
                // graphs still fold by owner, including changing parameterized
                // cycles whose selected native growth is checked separately.
                let schema = (
                    nominal,
                    self.program.contains_borrow(&ty).then(|| ty.clone()),
                );
                if !active.insert(schema.clone()) {
                    assert!(schema.1.is_none(), "finite borrowed cleanup schema");
                    continue;
                }
                pending.push(Visit::Leave(schema));
            }
            let schema = self.program.destruction(&ty);
            if let Some(function) = schema.hook {
                self.destruction_hook(function, &ty, &place, &destruction.site(path.clone()))?;
            }
            // The enclosing hook may change the tag. Read current shape only
            // after its effects. Finite sum payloads are alternatives, not a
            // sequence of simultaneously existing owned subtrees.
            if let DestructionContents::Variants(variants) = &schema.contents
                && !place.fields.contains(&Component::Element)
                && self.exact_address(&place)
                && !self.physical(&place).is_empty()
            {
                let contents = self.contents(&place, &ty, destruction.site(path.clone()).span());
                let tags = contents.presence.tags(&[]).expect("initialized sum shape");
                let remaining = tags
                    .iter()
                    .rev()
                    .map(|&tag| (tag, variants[tag].clone()))
                    .collect();
                pending.push(Visit::Sum {
                    place,
                    remaining,
                    before: Box::new(self.snapshot()),
                    paths: vec![],
                });
                continue;
            }
            // Reload after enclosing hooks: they may populate a formerly empty
            // collection. Only an exact, current owned occurrence can exclude
            // all child visits; a nested Element is still a multiplicity summary.
            if matches!(schema.contents, DestructionContents::Elements(_))
                && !place.fields.contains(&Component::Element)
                && !self
                    .contents(&place, &ty, destruction.site(path.clone()).span())
                    .presence
                    .may_contain(&[Component::Element])
            {
                continue;
            }
            if let DestructionContents::Elements(child) = &schema.contents
                && crate::check::types::member_has_exclusive(self.program, child)
            {
                self.destruction_members(&place, child, destruction.site(path))?;
                continue;
            }
            // Element schemas still summarize multiplicity; the current Shared
            // restriction permits conservative traversal, not exclusive rights.
            for (component, child) in schema.contents.components().rev() {
                let mut nested = path.clone();
                nested.push(component);
                pending.push(Visit::Enter(nested, child));
            }
        }
        Ok(())
    }

    fn destruction_family(
        &mut self,
        place: &Place,
        parameter: crate::ir::parameters::TypeParameter,
        site: &CallSite,
    ) -> Result<()> {
        use crate::check::authority::{Access, Requirement, proof::Proof};

        self.destruction_storage(place, site)?;
        let contents = self.contents(place, &Ty::Parameter(parameter), site.span());
        if !contents.presence.may_contain(&[]) {
            return Ok(());
        }
        let permission = self
            .suppliers
            .graph_ownership(self.function, parameter, &contents, &[]);
        if permission == Proof::no() {
            return Err(crate::source::Diagnostic::new(
                site.span(),
                "T010",
                "unknown family destruction requires an owned whole value with established lineage",
            ));
        }
        self.proofs.accesses.push(Access {
            kind: Requirement::Family,
            permission,
            span: site.span(),
        });
        // T's representation is opaque here. Closed complete disposal
        // instantiates checked cleanup interfaces at invocation; other calls
        // reconstruct permitted hidden writes from actual input graphs. Neither
        // uses a private harmless-Drop summary. Expiration/replacement retires this occurrence;
        // do not erase supplier loans that continuing caller storage may retain.
        Ok(())
    }

    fn destruction_hook(
        &mut self,
        function: usize,
        ty: &Ty,
        place: &Place,
        site: &CallSite,
    ) -> Result<()> {
        use crate::ir::{
            capabilities::Position,
            loans::{Access, Site},
            origins::{Origin, Site as OriginSite},
        };
        self.destruction_storage(place, site)?;
        // Sparse canonical storage must still give every conditional descriptor
        // a position. Completion preserves missing DATA instead of seeding it.
        self.complete_storage_projection(place, ty, site.span());
        if self.destruction_member_hook(function, ty, place, site)? {
            return Ok(());
        }
        // One hook site can run in several selected-address worlds. Its
        // descriptor must identify that captured storage, not accumulate both
        // addresses while its current DATA still identifies only one world.
        let storage = place.selected_target().unwrap_or_else(|| place.clone());
        let borrowing = self.borrow_site(
            place,
            Access::Exclusive,
            Site::Destruction(site.clone(), storage.clone()),
            Position::Destruction(site.clone(), storage),
        );
        let origin = Origin::Inferred {
            function: self.function,
            site: OriginSite::Destruction(borrowing.roots()[0]),
            index: 0,
        };
        self.inference.witness_type(self.program, ty, origin);
        self.supply_origin(origin, borrowing.positions_at(&[]).cloned());
        let receiver = Ty::Reference {
            origin,
            access: Access::Exclusive,
            referent: Box::new(ty.clone()),
        };
        let header =
            crate::check::call_header::CallHeader::destructor(self.program, function, ty, origin);
        let operand = super::super::inputs::Operand {
            ty: &receiver,
            borrowing: &borrowing,
            place: None,
            span: site.span(),
        };
        let base = self.active_arguments.len();
        self.prepare_operand(operand, crate::ir::Passing::Take, site)?;
        let result = self.function_effects(&header, &[operand], site)?;
        self.active_arguments.truncate(base);
        assert!(
            result.is_empty(),
            "Drop returns Unit without borrowed output"
        );
        Ok(())
    }
}
