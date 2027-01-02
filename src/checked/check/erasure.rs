//! Checked heap ownership, erased interfaces, and coercion sites.

use super::*;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct DynTrait {
    pub primary: TraitRef,
    pub bindings: Vec<(String, Type)>,
    pub send: bool,
    pub share: bool,
}

pub(super) enum DynLookup<'a> {
    Named(&'a str),
    Cursor,
}

impl DynTrait {
    pub(crate) fn types(&self) -> impl Iterator<Item = &Type> {
        self.primary
            .args
            .iter()
            .chain(self.bindings.iter().map(|(_, ty)| ty))
    }

    pub(crate) fn map_types(&self, mut map: impl FnMut(&Type) -> Type) -> Self {
        Self {
            primary: TraitRef {
                trait_id: self.primary.trait_id,
                args: self.primary.args.iter().map(&mut map).collect(),
            },
            bindings: self
                .bindings
                .iter()
                .map(|(name, ty)| (name.clone(), map(ty)))
                .collect(),
            send: self.send,
            share: self.share,
        }
    }

    pub(crate) fn accepts(&self, other: &Self) -> bool {
        self.same_shape(other)
            && self.types().eq(other.types())
            && (!self.send || other.send)
            && (!self.share || other.share)
    }

    pub(crate) fn same_shape(&self, b: &Self) -> bool {
        let a = self;
        a.primary.trait_id == b.primary.trait_id
            && a.primary.args.len() == b.primary.args.len()
            && a.bindings
                .iter()
                .map(|(name, _)| name)
                .eq(b.bindings.iter().map(|(name, _)| name))
    }

    /// Breadth-first in declaration order. A diamond shares slots for the
    /// same inherited trait; conflicting inherited arguments are rejected.
    pub(crate) fn traits(&self, program: &CheckedProgram) -> Vec<TraitRef> {
        let mut traits = vec![self.primary.clone()];
        let mut seen = BTreeMap::from([(self.primary.trait_id, self.primary.args.clone())]);
        let mut index = 0;
        while let Some(tr) = traits.get(index) {
            let sub = [Type::CaptureAddress]
                .into_iter()
                .chain(tr.args.iter().cloned())
                .collect::<Vec<_>>();
            let supers = &program.traits[tr.trait_id.0].supertraits;
            for sup in supers {
                let sup = sup.substitute(&sub);
                match seen.entry(sup.trait_id) {
                    std::collections::btree_map::Entry::Occupied(entry)
                        if entry.get() == &sup.args => {}
                    std::collections::btree_map::Entry::Occupied(_) => {
                        // Keep the conflicting reference for the checker diagnostic,
                        // but do not expand a potentially exponential invalid graph.
                        traits.push(sup);
                        return traits;
                    }
                    std::collections::btree_map::Entry::Vacant(entry) => {
                        entry.insert(sup.args.clone());
                        traits.push(sup);
                    }
                }
            }
            index += 1;
        }
        traits
    }

    pub(crate) fn methods<'a>(
        &self,
        program: &'a CheckedProgram,
    ) -> impl Iterator<Item = (TraitRef, usize, &'a CheckedTraitMethod)> {
        self.traits(program).into_iter().flat_map(move |tr| {
            program.traits[tr.trait_id.0]
                .methods
                .iter()
                .enumerate()
                .filter(|(_, m)| {
                    m.generics.params.is_empty()
                        && m.params.first().is_some_and(|p| p.name == "self")
                })
                .map(move |(index, m)| (tr.clone(), index, m))
        })
    }
}

impl Checker<'_> {
    pub(in crate::checked::check) fn register_box(&mut self) {
        let elem = Type::Param(0);
        let owner = Type::Box(Box::new(elem.clone()));
        self.register_owner_constructor("Box", owner.clone(), BuiltinOp::Box(BoxOp::NewRecover));
        let inspect = self.register_container_intrinsic(
            "inspect",
            owner.clone(),
            Some("T"),
            vec![("self", ParamIntent::Read, owner)],
            Type::CaptureAddress,
            None,
            vec![],
            BuiltinOp::Box(BoxOp::Inspect),
        );
        self.checked.functions[inspect.0].project_item(elem, true);
    }

    pub(in crate::checked::check) fn box_type(
        &mut self,
        args: &[TypeArgument],
        env: &mut TypeEnv,
        span: Span,
    ) -> Result<Type> {
        let [TypeArgument::Type(elem) | TypeArgument::PathArg(elem)] = args else {
            return Err(invalid(span, "Box expects one type argument"));
        };
        let elem = if let TypeKind::Bound {
            mode: "dyn",
            bounds,
        } = &elem.kind
        {
            self.dyn_type(bounds, env, elem.span)?
        } else if let Some((inner, markers)) = elem.callback_parts() {
            let sig = self.callback_interface(inner, markers, env)?;
            if !sig.owned {
                return Err(invalid(
                    elem.span,
                    "a boxed callback must be owned; write `own` on its type",
                ));
            }
            Type::Callable(Box::new(sig))
        } else {
            let ty = self.ty_in(elem, env)?;
            self.require_storage("Box", &ty, env, elem.span)?;
            ty
        };
        Ok(Type::Box(Box::new(elem)))
    }

    pub(in crate::checked::check) fn dyn_type(
        &mut self,
        bounds: &[ast::Type],
        env: &mut TypeEnv,
        span: Span,
    ) -> Result<Type> {
        let (head, markers) = bounds.split_first().expect("dyn has a primary trait");
        let TypeKind::Path(parts) = &head.kind else {
            return Err(invalid(head.span, "expected a primary trait after dyn"));
        };
        let mut parts = parts.clone();
        let end = parts.last_mut().unwrap();
        let mut bindings = BTreeMap::new();
        let mut positional = Vec::new();
        for arg in std::mem::take(&mut end.arguments) {
            match arg {
                TypeArgument::Named(name, value) => {
                    let (TypeArgument::Type(ty) | TypeArgument::PathArg(ty)) = *value else {
                        return Err(invalid(
                            head.span,
                            "expected an associated type equality binding",
                        ));
                    };
                    if bindings
                        .insert(name.clone(), self.ty_in(&ty, env)?)
                        .is_some()
                    {
                        return Err(invalid(
                            ty.span,
                            format!("duplicate associated type binding {name}"),
                        ));
                    }
                }
                _ if bindings.is_empty() => positional.push(arg),
                _ => {
                    return Err(invalid(
                        head.span,
                        "trait arguments must precede associated type bindings",
                    ));
                }
            }
        }
        end.arguments = positional;
        let primary = self.resolve_trait_ref(
            &ast::Type {
                span: head.span,
                kind: TypeKind::Path(parts),
            },
            env,
        )?;
        let mut interface = DynTrait {
            primary,
            bindings: bindings.into_iter().collect(),
            send: false,
            share: false,
        };
        for marker in markers {
            let trait_ref = self.resolve_trait_ref(marker, env)?;
            let bit = if trait_ref.trait_id == self.checked.builtins.send_trait {
                &mut interface.send
            } else if trait_ref.trait_id == self.checked.builtins.share_trait {
                &mut interface.share
            } else {
                return Err(invalid(
                    marker.span,
                    "only Send and Share may follow a dyn interface",
                ));
            };
            if std::mem::replace(bit, true) {
                return Err(invalid(marker.span, "duplicate dyn marker"));
            }
        }
        if self.validate_bounds {
            self.validate_dyn(&interface, &env.generics, span)?;
        } else {
            self.pending_dyn
                .push((interface.clone(), env.generics.clone(), span));
        }
        Ok(Type::Dyn(Box::new(interface)))
    }

    pub(in crate::checked::check) fn validate_dyn(
        &self,
        interface: &DynTrait,
        env: &GenericParams,
        span: Span,
    ) -> Result<()> {
        let program = &self.checked;
        let b = program.builtins;
        let no_dyn =
            |message: &str| invalid(span, format!("trait is not dyn-compatible: {message}"));
        let traits = interface.traits(program);
        let mut seen = BTreeSet::new();
        let mut assoc = BTreeMap::new();
        for tr in &traits {
            if !seen.insert(tr.trait_id) {
                return Err(no_dyn("conflicting inherited trait arguments"));
            }
            if tr.trait_id == b.drop_trait {
                return Err(no_dyn("Drop is not a dispatch interface"));
            }
            if tr.trait_id == b.diagnostic_trait {
                return Err(no_dyn(
                    "Diagnostic requires a statically known representation",
                ));
            }
            if tr.trait_id == b.simd_lane_trait {
                return Err(no_dyn("SimdLane is not a dispatch interface"));
            }
            if [
                b.copy_trait,
                b.send_trait,
                b.share_trait,
                b.storable_trait,
                b.transfer_trait,
                b.zeroable_trait,
            ]
            .contains(&tr.trait_id)
            {
                if tr == &interface.primary {
                    return Err(no_dyn("a marker cannot be the primary trait"));
                }
                continue;
            }
            let def = &program.traits[tr.trait_id.0];
            if tr
                .args
                .iter()
                .any(|ty| type_any(ty, &|t| *t == Type::CaptureAddress))
            {
                return Err(no_dyn("an inherited trait argument requires concrete Self"));
            }
            let subst = [Type::Dyn(Box::new(interface.clone()))]
                .into_iter()
                .chain(tr.args.iter().cloned())
                .collect::<Vec<_>>();
            for (param, ty) in def.generics.params.iter().zip(&tr.args) {
                for bound in &param.bounds {
                    let bound = bound.substitute_and_normalize(program, env, &tr.args);
                    if !ty.implements_trait(program, env, &bound) {
                        return Err(no_dyn("a trait type argument does not satisfy its bound"));
                    }
                }
            }
            for at in &def.assoc_types {
                if assoc.insert(at.name.as_str(), tr).is_some() {
                    return Err(no_dyn("an inherited associated type name is ambiguous"));
                }
                let Some((_, ty)) = interface.bindings.iter().find(|(name, _)| name == &at.name)
                else {
                    return Err(invalid(
                        span,
                        format!("missing associated type binding {}", at.name),
                    ));
                };
                for bound in &at.bounds {
                    let bound = bound.substitute_and_normalize(program, env, &subst);
                    if !ty.implements_trait(program, env, &bound) {
                        return Err(invalid(
                            span,
                            format!(
                                "associated type binding {} does not satisfy its bound",
                                at.name
                            ),
                        ));
                    }
                }
            }
        }
        for (name, _) in &interface.bindings {
            if !assoc.contains_key(name.as_str()) {
                return Err(invalid(
                    span,
                    format!("unknown associated type binding {name}"),
                ));
            }
        }
        for (tr, _, method) in interface.methods(program) {
            let subst = std::iter::once(Type::CaptureAddress)
                .chain(tr.args.iter().cloned())
                .collect::<Vec<_>>();
            let requires_self = |ty: &Type| match ty {
                Type::AssocProj {
                    base,
                    trait_ref,
                    assoc: name,
                } if **base == Type::Param(0) => !assoc.get(name.as_str()).is_some_and(|tr| {
                    tr.normalize(program, env)
                        == trait_ref.substitute_and_normalize(program, env, &subst)
                }),
                _ => *ty == Type::Param(0) || matches!(ty, Type::Callable(sig) if sig.owned),
            };
            let type_params = program.traits[tr.trait_id.0].generics.params.len();
            if method.params[0].ty != Type::Param(0)
                || !method.generics.predicates.is_empty()
                || method.params[1..]
                    .iter()
                    .map(|p| &p.ty)
                    .chain([&method.return_ty])
                    .chain(&method.result_header_err)
                    .any(|ty| {
                        ty.contains_param(type_params + 1)
                            || needs_concrete_self(ty, &requires_self)
                    })
            {
                return Err(no_dyn(&format!(
                    "method {} has no fixed erased signature",
                    method.name
                )));
            }
        }
        Ok(())
    }
}

fn type_any(ty: &Type, pred: &impl Fn(&Type) -> bool) -> bool {
    if pred(ty) {
        return true;
    }
    let mut found = false;
    ty.map_children(|t| {
        found |= type_any(t, pred);
        Type::Void
    });
    found
}

fn needs_concrete_self(ty: &Type, pred: &impl Fn(&Type) -> bool) -> bool {
    if let Type::AssocProj {
        base, trait_ref, ..
    } = ty
        && **base == Type::Param(0)
    {
        return pred(ty) || trait_ref.args.iter().any(|t| needs_concrete_self(t, pred));
    }
    if pred(ty) {
        return true;
    }
    let mut found = false;
    ty.map_children(|t| {
        found |= needs_concrete_self(t, pred);
        Type::Void
    });
    found
}

pub(super) fn erased_box(ty: &Type) -> Option<&DynTrait> {
    match ty {
        Type::Box(elem) => match elem.as_ref() {
            Type::Dyn(interface) => Some(interface),
            _ => None,
        },
        _ => None,
    }
}

impl Body<'_, '_> {
    pub(super) fn expr_with_access(
        &mut self,
        expr: &ast::Expr,
        expected: Option<&Type>,
        exclusive: bool,
    ) -> Result<CheckedExpr> {
        if let Some(expected) = expected
            && self.normalize(expected).is_erased_box()
        {
            let normalized = self.normalize(expected);
            let hint = match expr.kind {
                E::Call(..) | E::Propagate(_) | E::Catch { .. }
                    if normalized.boxed_callable().is_some() =>
                {
                    return self.expr_inner(
                        expr,
                        super::call::CallHint::Exact(Some(expected)),
                        exclusive,
                    );
                }
                E::Block(_)
                | E::Group(_)
                | E::If { .. }
                | E::Match { .. }
                | E::Scope { .. }
                | E::With { .. } => Some(expected),
                _ => None,
            };
            let value = self.expr_inner(expr, super::call::CallHint::Exact(hint), exclusive)?;
            return self.erase_owner(value, expected);
        }
        let value = self.expr_inner(expr, super::call::CallHint::Exact(expected), exclusive)?;
        if self.widen_index_at == Some(expr.span)
            && expected.is_some_and(|ty| self.normalize(ty) == Type::Int)
        {
            Ok(self.widen_index(value))
        } else {
            Ok(value)
        }
    }

    fn witness(&self, concrete: &Type, interface: &DynTrait, span: Span) -> Result<()> {
        let program = self.program();
        let env = &self.env.generics;
        // Borrowed witnesses describe dispatch, not owned storage.
        let bounds = [
            (interface.send, program.builtins.send_trait),
            (interface.share, program.builtins.share_trait),
        ];
        let check = |tr: &TraitRef| {
            if concrete.implements_trait(program, env, tr) {
                Ok(())
            } else {
                Err(invalid(
                    span,
                    format!(
                        "{} does not implement {} for dyn erasure",
                        concrete.display_in(program, env),
                        tr.display_in(program, env)
                    ),
                ))
            }
        };
        for tr in interface.traits(program) {
            let tr = tr.normalize(program, env);
            check(&tr)?;
            for at in &program.traits[tr.trait_id.0].assoc_types {
                let actual = self.normalize(&Type::AssocProj {
                    base: Box::new(concrete.clone()),
                    trait_ref: tr.clone(),
                    assoc: at.name.clone(),
                });
                let expected = &interface
                    .bindings
                    .iter()
                    .find(|(name, _)| name == &at.name)
                    .expect("checked binding")
                    .1;
                if actual != self.normalize(expected) {
                    return Err(invalid(
                        span,
                        format!(
                            "associated type {} does not match the dyn binding: expected {}, found {}",
                            at.name,
                            expected.display_in(program, env),
                            actual.display_in(program, env)
                        ),
                    ));
                }
            }
        }
        for (needed, trait_id) in bounds {
            if needed {
                check(&TraitRef {
                    trait_id,
                    args: vec![],
                })?;
            }
        }
        Ok(())
    }

    pub(super) fn has_box_trait_method(&self, ty: &Type, name: &str, span: Span) -> bool {
        let program = self.program();
        self.checker
            .traits_in_scope(span.file)
            .into_iter()
            .any(|trait_id| {
                let tr = &program.traits[trait_id.0];
                tr.methods
                    .iter()
                    .any(|m| m.name == name && m.params.first().is_some_and(|p| p.name == "self"))
                    && if tr.generics.params.is_empty() {
                        ty.implements_trait(
                            program,
                            &self.env.generics,
                            &TraitRef {
                                trait_id,
                                args: vec![],
                            },
                        )
                    } else {
                        program
                            .impls
                            .iter()
                            .filter(|imp| imp.trait_ref.trait_id == trait_id)
                            .any(|imp| {
                                let mut bindings = vec![None; imp.generics.params.len()];
                                self.unify_pattern(&imp.target_ty, ty, &mut bindings)
                                    && bindings
                                        .into_iter()
                                        .collect::<Option<Vec<_>>>()
                                        .is_some_and(|subst| {
                                            ty.implements_trait(
                                                program,
                                                &self.env.generics,
                                                &imp.trait_ref.substitute(&subst),
                                            )
                                        })
                            })
                    }
            })
    }

    pub(super) fn box_payload(&mut self, base: CheckedExpr) -> Result<CheckedExpr> {
        let Type::Box(elem) = self.normalize(&base.ty) else {
            return Ok(base);
        };
        if matches!(*elem, Type::Dyn(_) | Type::Callable(_)) {
            return Ok(base);
        }
        let span = base.span;
        self.project(base, Projection::BoxPayload, *elem, span, None)
    }

    pub(super) fn consume_receiver(&mut self, value: CheckedExpr) -> Result<CheckedExpr> {
        if value.place().is_some() && value.acquisition != Some(Acquisition::Move) {
            return Err(Diagnostic::invalid(
                "V1002",
                "consuming a named receiver requires take; write (take receiver).method(...)",
            )
            .at(value.span));
        }
        let (base, elem) = match &value.kind {
            C::Project(base, Projection::BoxPayload) => (base.as_ref().clone(), value.ty.clone()),
            C::Place(place) if matches!(place.projections.last(), Some(Projection::BoxPayload)) => {
                let mut place = place.clone();
                place.projections.pop();
                place.ty = Type::Box(Box::new(value.ty.clone()));
                (
                    self.node(value.span, place.ty.clone(), C::Place(place)),
                    value.ty,
                )
            }
            _ => return self.own(value),
        };
        let base = self.own(base)?;
        Ok(self.node(
            base.span,
            elem,
            C::Call(
                CallTarget::Builtin(BuiltinOp::Box(BoxOp::IntoInner)),
                vec![CheckedArgument {
                    parameter: 0,
                    acquisition: Acquisition::Move,
                    value: base,
                }],
            ),
        ))
    }

    fn erase(
        &mut self,
        value: CheckedExpr,
        target: Erasure,
        ty: Type,
        acquisition: Acquisition,
    ) -> CheckedExpr {
        self.node(
            value.span,
            ty,
            C::Call(
                CallTarget::Erase(target),
                vec![CheckedArgument {
                    parameter: 0,
                    acquisition,
                    value,
                }],
            ),
        )
    }

    pub(super) fn erase_owner(
        &mut self,
        value: CheckedExpr,
        expected: &Type,
    ) -> Result<CheckedExpr> {
        let expected = self.normalize(expected);
        if !expected.is_erased_box() {
            return Ok(value);
        }
        let actual = self.normalize(&value.ty);
        if actual == expected || actual == Type::Never {
            return Ok(value);
        }
        let Type::Box(elem) = actual else {
            self.expect(value.span, &value.ty, Some(&expected))?;
            return Ok(value);
        };
        if value.place().is_some() && value.acquisition != Some(Acquisition::Move) {
            return Err(invalid(
                value.span,
                "erasing a named Box owner requires take; bind the erased box before borrowing it",
            ));
        }
        if matches!(*elem, Type::Callable(_)) {
            return Err(invalid(
                value.span,
                "cannot change an erased callable interface",
            ));
        }
        let erasure = if let Some(target) = expected.boxed_callable() {
            let mut signature = self
                .callable_signature(&elem)
                .ok_or_else(|| invalid(value.span, "expected a boxed owned callable"))?;
            // A native function pointer owns no captures.
            if matches!(*elem, Type::FnPointer(_)) {
                signature.owned = true;
            }
            if !target.accepts(&signature) {
                return Err(invalid(
                    value.span,
                    format!(
                        "cannot erase {} as {}",
                        elem.display_in(self.program(), &self.env.generics),
                        expected.display_in(self.program(), &self.env.generics)
                    ),
                ));
            }
            let program = self.program();
            for (required, trait_id) in [
                (target.send, program.builtins.send_trait),
                (target.share, program.builtins.share_trait),
            ] {
                if required {
                    let bound = TraitRef {
                        trait_id,
                        args: vec![],
                    };
                    if !elem.implements_trait(program, &self.env.generics, &bound) {
                        return Err(invalid(
                            value.span,
                            format!(
                                "{} does not implement {}",
                                elem.display_in(program, &self.env.generics),
                                bound.display_in(program, &self.env.generics),
                            ),
                        ));
                    }
                }
            }
            Erasure::Callable(Box::new(target.clone()))
        } else {
            let target = erased_box(&expected).expect("erased trait owner");
            if let Type::Dyn(source) = elem.as_ref() {
                self.check_reborrow(source, target, value.span)?;
                Erasure::Reborrow
            } else {
                self.checker
                    .check_region_item("dyn erasure", &elem, &self.env, value.span)?;
                self.witness(&elem, target, value.span)?;
                Erasure::Concrete(Box::new(target.clone()))
            }
        };
        let value = self.own(value)?;
        Ok(self.erase(value, erasure, expected, Acquisition::Move))
    }

    fn check_reborrow(&self, source: &DynTrait, target: &DynTrait, span: Span) -> Result<()> {
        if !target.accepts(source) {
            return Err(invalid(
                span,
                "dyn coercion must preserve the trait and associated bindings and cannot add Send or Share",
            ));
        }
        Ok(())
    }

    pub(super) fn erase_borrow(
        &mut self,
        mut value: CheckedExpr,
        target: &DynTrait,
        intent: ParamIntent,
    ) -> Result<CheckedExpr> {
        let ty = Type::Dyn(Box::new(target.clone()));
        let actual = self.normalize(&value.ty);
        if intent == ParamIntent::Take || value.acquisition == Some(Acquisition::Move) {
            return Err(invalid(
                value.span,
                "a dyn parameter borrows its argument; it cannot take it",
            ));
        }
        if intent.access() == ParamIntent::Mut {
            self.writable_expr(&value)?;
        }
        if actual == ty || actual == Type::Never {
            return Ok(value);
        }
        let erasure = if let Some(source) = erased_box(&actual).or_else(|| match &actual {
            Type::Dyn(source) => Some(source.as_ref()),
            _ => None,
        }) {
            self.check_reborrow(source, target, value.span)?;
            Erasure::Reborrow
        } else {
            let boxed = self.witness(&actual, target, value.span);
            if let Type::Box(elem) = &actual
                && !actual.is_erased_box()
            {
                match (boxed, self.witness(elem, target, value.span)) {
                    (Ok(()), Ok(())) => {
                        return Err(invalid(
                            value.span,
                            "ambiguous dyn coercion: both the box and its payload implement the interface",
                        ));
                    }
                    (Err(_), Ok(())) => value = self.box_payload(value)?,
                    (Ok(()), Err(_)) => (),
                    (Err(_), Err(error)) => return Err(error),
                }
            } else {
                boxed?;
            }
            Erasure::Concrete(Box::new(target.clone()))
        };
        Ok(self.erase(
            value,
            erasure,
            ty,
            if intent.access() == ParamIntent::Mut {
                Acquisition::Mut
            } else {
                Acquisition::Read
            },
        ))
    }

    pub(super) fn dyn_method(
        &mut self,
        base: CheckedExpr,
        lookup: DynLookup<'_>,
        explicit: Option<&[Type]>,
        args: &[ast::Argument],
        span: Span,
    ) -> Result<(Type, C)> {
        let receiver = self.normalize(&base.ty);
        let (interface, owned) = match &receiver {
            Type::Dyn(interface) => (interface.as_ref(), false),
            receiver => (erased_box(receiver).expect("erased receiver"), true),
        };
        let mut methods =
            interface
                .methods(self.program())
                .enumerate()
                .filter(|(_, (tr, _, m))| match lookup {
                    DynLookup::Named(name) => m.name == name,
                    DynLookup::Cursor => tr.trait_id == self.program().builtins.cursor_trait,
                });
        let Some((slot, (tr, method_index, method))) = methods.next() else {
            let DynLookup::Named(name) = lookup else {
                return Err(self.missing_cursor(&receiver, span));
            };
            return Err(invalid(
                span,
                format!(
                    "no erased method {name}; static and generic methods require a concrete receiver"
                ),
            ));
        };
        if methods.next().is_some() {
            return Err(invalid(
                span,
                format!("ambiguous erased method {}", method.name),
            ));
        }
        let method = method.clone();
        drop(methods);
        if explicit.is_some_and(|args| !args.is_empty()) || args.len() + 1 != method.params.len() {
            return Err(invalid(span, "incorrect arguments for erased method"));
        }
        let subst = [Type::Dyn(Box::new(interface.clone()))]
            .into_iter()
            .chain(tr.args.iter().cloned())
            .collect::<Vec<_>>();
        let result = self.method_result(&method, &subst);
        let mut params = method.params;
        params[0].ty = receiver;
        let mut base = base;
        let acquisition = match params[0].intent {
            ParamIntent::Read | ParamIntent::RangeRead => Acquisition::Read,
            ParamIntent::Mut | ParamIntent::RangeMut => {
                self.writable_expr(&base)?;
                Acquisition::Mut
            }
            ParamIntent::Take if owned => {
                base = self.consume_receiver(base)?;
                Acquisition::Move
            }
            ParamIntent::Take => {
                return Err(invalid(
                    span,
                    "a take self method requires an owned Box[dyn Trait]",
                ));
            }
        };
        let mut checked = vec![CheckedArgument {
            parameter: 0,
            acquisition,
            value: base,
        }];
        let mut used = BTreeSet::from([0]);
        for (pos, arg) in args.iter().enumerate() {
            let index = if let Some(name) = &arg.name {
                params.iter().position(|p| &p.name == name).ok_or_else(|| {
                    invalid(arg.value.span, format!("unknown parameter label {name}"))
                })?
            } else {
                pos + 1
            };
            if !used.insert(index) {
                return Err(invalid(arg.value.span, "parameter supplied twice"));
            }
            let p = &mut params[index];
            // Use the same callback checks (including explicit transfer of
            // named affine arguments) as a call through a trait bound.
            let fixed =
                p.ty.substitute_and_normalize(self.program(), &self.env.generics, &subst);
            checked.push(if matches!(p.ty, Type::Callable(_)) {
                let mut solved = subst.iter().cloned().map(Some).collect::<Vec<_>>();
                self.trait_argument(p, &arg.value, &mut solved)?
            } else {
                self.argument(&arg.value, index, p.intent, Some(&fixed))?
            });
            p.ty = fixed;
        }
        self.checker.check_view_storage(&result, &self.env, span)?;
        for arg in &checked {
            self.checker
                .check_view_storage(&arg.value.ty, &self.env, arg.value.span)?;
        }
        Ok((
            result,
            C::Call(
                CallTarget::DynMethod {
                    trait_id: tr.trait_id,
                    trait_args: tr.args.clone(),
                    method_index,
                    slot: slot + 1,
                    params,
                },
                checked,
            ),
        ))
    }
}
