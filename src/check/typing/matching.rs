use super::Elaborator;
use crate::{
    ast,
    ir::{MatchTest, Tag, Ty, TypeVariable, loans::Access},
    source::{Diagnostic, Result, Span},
};

impl Elaborator<'_> {
    fn match_cases(&self, ty: &Ty, span: Span) -> Result<Vec<MatchTest>> {
        Ok(match ty {
            Ty::Bool => vec![MatchTest::Bool(false), MatchTest::Bool(true)],
            Ty::Result(ok, error) => [(Tag::Ok, ok), (Tag::Err, error)]
                .into_iter()
                .filter(|(_, ty)| self.inhabited(ty) != Some(false))
                .map(|(tag, _)| MatchTest::Variant(tag))
                .collect(),
            Ty::Enum(id, _) => (0..self.values.program.enums[*id].variants.len())
                .filter(|&variant| {
                    self.values
                        .program
                        .variant_type(ty, variant)
                        .as_ref()
                        .is_none_or(|ty| self.inhabited(ty) != Some(false))
                })
                .map(|variant| MatchTest::Variant(Tag::Variant { id: *id, variant }))
                .collect(),
            Ty::BuiltinEnum(kind) => kind
                .variants()
                .iter()
                .copied()
                .map(|variant| MatchTest::Variant(Tag::Builtin(variant)))
                .collect(),
            _ if !(self.inhabited(ty) != Some(false)) => Vec::new(),
            _ => {
                return Err(Diagnostic::new(
                    span,
                    "T001",
                    "literal or constructor patterns require Bool, Result, or enum",
                ));
            }
        })
    }

    pub(super) fn matching(
        &mut self,
        value: &ast::Expr,
        arms: &[ast::Arm],
        expected: Option<&Ty>,
        required: bool,
        span: Span,
        admitted: bool,
    ) -> Result<Ty> {
        let mut value_ty = self.expr(value, None, true, admitted)?;
        let scrutinee_ty = value_ty.clone();
        let reference = matches!(value_ty, Ty::Reference { .. });
        let structural = arms.iter().any(|arm| {
            matches!(
                arm.pattern.kind,
                ast::PatternKind::Constructor { .. } | ast::PatternKind::Bool(_)
            )
        });
        let mut borrow = None;
        if structural {
            // A structural pattern peels reference shells only to reach its
            // tested shape; whole/wildcard patterns never do.
            while let Ty::Reference {
                access, referent, ..
            } = value_ty
            {
                borrow = Some(match (borrow, access) {
                    (Some(Access::Shared), _) | (_, Access::Shared) => Access::Shared,
                    _ => Access::Exclusive,
                });
                value_ty = *referent;
            }
        }
        let unresolved = matches!(value_ty, Ty::TypeVariable(_));
        if unresolved {
            let Some(arm) = arms.iter().find(|arm| {
                matches!(
                    arm.pattern.kind,
                    ast::PatternKind::Constructor { .. } | ast::PatternKind::Bool(_)
                )
            }) else {
                // A catchall covers variants, but cannot guess a scrutinee type.
                return Ok(self.deferred(span));
            };
            let shape = if let Some(shape) = self.match_shapes.get(&span) {
                self.resolved(shape)
            } else {
                let shape = if let ast::PatternKind::Constructor { path, .. } = &arm.pattern.kind {
                    let path = path.path().expect("parsed pattern path");
                    if path.names.len() == 1 && matches!(path.names[0].as_str(), "Ok" | "Err") {
                        Ty::Result(
                            Box::new(self.components.variable(TypeVariable::Result(span, false))),
                            Box::new(self.components.variable(TypeVariable::Result(span, true))),
                        )
                    } else {
                        let constructor = self
                            .values
                            .constructor(&path, arm.pattern.span, None)?
                            .ok_or_else(|| {
                            Diagnostic::new(arm.pattern.span, "N002", "unknown match constructor")
                        })?;
                        self.prepare_use(&constructor.owner)?;
                        self.resolved(&constructor.owner.application.ty)
                    }
                } else {
                    Ty::Bool
                };
                self.match_shapes.insert(span, shape.clone());
                shape
            };
            self.defer_match(value_ty, shape.clone(), span);
            value_ty = shape;
        } else if let Some(shape) = self.match_shapes.get(&span).cloned() {
            self.constrain(&value_ty, &shape, span)?;
        }
        if arms.is_empty() && !structural && self.inhabited(&value_ty) != Some(false) {
            let nominal = matches!(value_ty, Ty::Result(..) | Ty::Enum(..))
                || matches!(&value_ty, Ty::Reference { referent, .. }
                    if matches!(referent.as_ref(), Ty::Result(..) | Ty::Enum(..)));
            return Err(Diagnostic::new(
                span,
                if nominal { "T004" } else { "T001" },
                "empty match requires a proved-uninhabited scrutinee",
            ));
        }
        let cases = if structural {
            self.match_cases(&value_ty, span)?
        } else {
            Vec::new()
        };
        self.facts.match_cases.insert(span, cases.clone());
        let mut uncertain = unresolved
            || match &value_ty {
                Ty::Result(ok, error) => {
                    self.inhabited(ok).is_none() || self.inhabited(error).is_none()
                }
                _ => false,
            };
        let mut seen = Vec::new();
        let mut catchall = false;
        let mut ty = Ty::Never;
        for arm in arms {
            if catchall {
                return Err(Diagnostic::new(
                    arm.pattern.span,
                    "T004",
                    "a catchall must be the final match arm",
                ));
            }
            let (reachable, pattern) = if let ast::PatternKind::Constructor { path, payload } =
                &arm.pattern.kind
            {
                let constructor = self
                    .values
                    .constructor(
                        &path.path().expect("parsed pattern path"),
                        arm.pattern.span,
                        Some(&value_ty),
                    )?
                    .ok_or_else(|| {
                        Diagnostic::new(arm.pattern.span, "N002", "unknown match constructor")
                    })?;
                self.prepare_use(&constructor.owner)?;
                self.constrain(
                    &constructor.owner.application.ty,
                    &value_ty,
                    arm.pattern.span,
                )?;
                let test = MatchTest::Variant(constructor.tag);
                if seen.contains(&test) {
                    return Err(Diagnostic::new(
                        arm.pattern.span,
                        "T004",
                        "duplicate match arm",
                    ));
                }
                seen.push(test);
                let readiness = if unresolved {
                    None
                } else {
                    constructor
                        .payload
                        .as_ref()
                        .map_or(Some(true), |ty| self.inhabited(ty))
                };
                uncertain |= readiness.is_none();
                let reachable = readiness == Some(true)
                    && self.inhabited(&value_ty) != Some(false)
                    && cases.contains(&test);
                let pattern = match (&constructor.payload, payload) {
                    (Some(payload), Some(pattern)) => {
                        self.resolve_pattern(pattern, payload, borrow, false)?
                    }
                    (None, None) => super::ResolvedPattern::default(),
                    _ => {
                        return Err(Diagnostic::new(
                            arm.pattern.span,
                            "T001",
                            "pattern payload does not match the variant",
                        ));
                    }
                };
                self.facts
                    .constructors
                    .insert(arm.pattern.span, constructor);
                (reachable, pattern)
            } else if let ast::PatternKind::Bool(value) = arm.pattern.kind {
                self.constrain(&Ty::Bool, &value_ty, arm.pattern.span)?;
                let test = MatchTest::Bool(value);
                if seen.contains(&test) {
                    return Err(Diagnostic::new(
                        arm.pattern.span,
                        "T004",
                        "duplicate match arm",
                    ));
                }
                seen.push(test);
                (
                    !unresolved && cases.contains(&test),
                    super::ResolvedPattern::default(),
                )
            } else if matches!(arm.pattern.kind, ast::PatternKind::Binding { .. }) {
                catchall = true;
                let reachable = !unresolved
                    && self.inhabited(&value_ty) != Some(false)
                    && (!structural || cases.iter().any(|case| !seen.contains(case)));
                let mut pattern = super::ResolvedPattern::default();
                let local = self.flow.bindings[&arm.pattern.span];
                self.pattern_leaf(
                    local,
                    arm.pattern.span,
                    &scrutinee_ty,
                    None,
                    &[],
                    &mut pattern,
                )?;
                (reachable, pattern)
            } else {
                catchall = true;
                let reachable = !unresolved
                    && self.inhabited(&value_ty) != Some(false)
                    && (!structural || cases.iter().any(|case| !seen.contains(case)));
                let mut pattern = super::ResolvedPattern::default();
                let local = self.flow.bindings[&arm.pattern.span];
                if reference {
                    // The wildcard matches the descriptor without peeling it;
                    // record the local's type but acquire no referent binding.
                    self.facts.locals.insert(local, scrutinee_ty.clone());
                } else {
                    self.pattern_leaf(local, arm.pattern.span, &value_ty, None, &[], &mut pattern)?;
                }
                (reachable, pattern)
            };
            self.facts.patterns.insert(arm.pattern.span, pattern);
            let inferred = (ty != Ty::Never).then_some(&ty);
            let body = self.block(
                &arm.body,
                if reachable {
                    expected.or(inferred)
                } else {
                    None
                },
                required && reachable,
                admitted && reachable,
            )?;
            if reachable {
                ty = self.joined(&ty, &body, span)?;
            }
        }
        if !uncertain && !catchall && cases.iter().any(|case| !seen.contains(case)) {
            return Err(Diagnostic::new(
                span,
                "T004",
                "match must handle every case",
            ));
        }
        Ok(if uncertain { self.deferred(span) } else { ty })
    }
}
