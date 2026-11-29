//! Input equations are staged after public contexts and before shared views vote.
use super::Elaborator;
use crate::{
    ast,
    ir::{Ty, TypeVariable, loans::Access, origins::Origin, parameters::Argument},
    source::{Diagnostic, Result, Span},
};
use std::{borrow::Cow, collections::BTreeMap};

#[derive(Clone, Copy)]
pub(in crate::check) enum View {
    Borrow(usize),
    ListSlice(usize),
    ExclusiveListSlice,
    ExclusiveBorrow { dereference: bool, slice: bool },
}

#[derive(Clone)]
enum Kind {
    Value,
    ExclusiveSlice,
    ExclusivePlace,
    PendingPlace,
    Shared { target: Option<Ty> },
}

struct Input {
    actual: Option<Ty>,
    expected: Ty,
    kind: Option<Kind>,
    done: bool,
    view: Option<View>,
    data: bool,
    exclusive_call: bool,
}

#[derive(Default)]
pub(super) struct Inputs(BTreeMap<Span, Input>);

impl Elaborator<'_> {
    pub(super) fn begin_inputs(&mut self) {
        self.facts.views.clear();
        self.facts.call_reborrows.clear();
        for input in self.inputs.0.values_mut() {
            input.actual = None;
        }
    }

    pub(super) fn prepare_input(&mut self, span: Span, expected: &Ty) {
        self.register_input(span, expected, true);
    }

    pub(super) fn prepare_call_input(&mut self, span: Span, expected: &Ty) {
        if self.inputs.0.contains_key(&span) {
            return;
        }
        // Freeze the receiving shell, not the type inferred later from the
        // argument. An unspecified T slot is ordinary acquisition even when
        // inference eventually substitutes an exclusive reference.
        let exclusive = matches!(
            expected,
            Ty::Reference {
                access: Access::Exclusive,
                ..
            }
        );
        self.prepare_input(span, expected);
        self.inputs
            .0
            .get_mut(&span)
            .expect("registered input")
            .exclusive_call = exclusive;
    }

    pub(super) fn prepare_context_input(&mut self, span: Span, expected: &Ty) {
        self.register_input(span, expected, false);
    }

    fn register_input(&mut self, span: Span, expected: &Ty, data: bool) {
        if self.inputs.0.contains_key(&span) {
            return;
        }
        self.inputs.0.insert(
            span,
            Input {
                actual: None,
                expected: expected.clone(),
                kind: None,
                done: false,
                view: None,
                data,
                exclusive_call: false,
            },
        );
    }

    pub(super) fn shared_input(&self, span: Span) -> bool {
        self.inputs
            .0
            .get(&span)
            .is_some_and(|input| match input.kind {
                Some(Kind::Shared { .. }) => true,
                Some(
                    Kind::Value | Kind::ExclusiveSlice | Kind::ExclusivePlace | Kind::PendingPlace,
                ) => false,
                None => matches!(
                    self.resolved(&input.expected),
                    Ty::Reference {
                        access: Access::Shared,
                        ..
                    }
                ),
            })
    }

    pub(super) fn call_input(
        &mut self,
        syntax: &ast::Expr,
        expected: &Ty,
        admitted: bool,
    ) -> Result<Ty> {
        self.prepare_call_input(syntax.span, expected);
        let actual = self.expr(syntax, Some(expected), false, admitted)?;
        if self.inputs.0[&syntax.span].exclusive_call {
            self.select_call_reborrow(syntax, &actual);
        }
        self.input_equation(&actual, expected, syntax.span)?;
        Ok(actual)
    }

    pub(super) fn select_call_reborrow(&mut self, syntax: &ast::Expr, actual: &Ty) {
        let place = matches!(syntax.kind, ast::ExprKind::Deref(_))
            || matches!(syntax.kind, ast::ExprKind::Name(_)) && self.flow.local(syntax).is_some()
            || matches!(
                self.facts.fields.get(&syntax.span),
                Some(super::Field::Record(_))
            )
            || self.facts.indices.contains(&syntax.span);
        if place
            && matches!(
                self.resolved(actual),
                Ty::Reference {
                    access: Access::Exclusive,
                    ..
                }
            )
        {
            self.facts.call_reborrows.insert(syntax.span);
        }
    }

    pub(super) fn target_binding(
        &mut self,
        binding: ast::TargetBinding,
        annotation: Option<&ast::TypeExpr>,
        value: &ast::Expr,
        span: Span,
        admitted: bool,
    ) -> Result<Ty> {
        let access = match binding {
            ast::TargetBinding::Shared => Access::Shared,
            ast::TargetBinding::Exclusive => Access::Exclusive,
        };
        let origin = Origin::inferred(self.values.function, span, 0);
        let expected = match annotation {
            Some(annotation) => self.local_type_application(annotation, Some((access, origin)))?,
            None => Ty::Reference {
                origin,
                access,
                referent: Box::new(self.components.variable(TypeVariable::TargetBinding(span))),
            },
        };
        let actual = self.expr(value, Some(&expected), false, admitted)?;
        self.facts
            .locals
            .insert(self.flow.bindings[&span], expected.clone());
        if self.inhabited(&actual) == Some(false) {
            if annotation.is_none() {
                let Ty::Reference { referent, .. } = &expected else {
                    unreachable!()
                };
                self.constrain_shape(&Ty::Never, referent, span)?;
            }
            return Ok(actual);
        }
        self.prepare_context_input(value.span, &expected);
        if access == Access::Exclusive {
            let kind = if matches!(value.kind, ast::ExprKind::Deref(_))
                || matches!(value.kind, ast::ExprKind::Name(_)) && self.flow.local(value).is_some()
                || matches!(
                    self.facts.fields.get(&value.span),
                    Some(super::Field::Record(_))
                )
                || self.facts.indices.contains(&value.span)
            {
                Some(Kind::ExclusivePlace)
            } else if matches!(
                value.kind,
                ast::ExprKind::Field(..) | ast::ExprKind::Bracket { .. }
            ) && matches!(self.resolved(&actual), Ty::TypeVariable(_))
            {
                // An unresolved field/index is not evidence of a computed reference.
                Some(Kind::PendingPlace)
            } else {
                None
            };
            let input = self.inputs.0.get_mut(&value.span).expect("target input");
            if let Some(kind) = kind {
                input.kind = Some(kind);
            } else if matches!(input.kind, Some(Kind::PendingPlace)) {
                input.kind = None;
            }
        }
        self.input_equation(&actual, &expected, value.span)?;
        Ok(actual)
    }

    pub(super) fn input_equation(&mut self, actual: &Ty, expected: &Ty, span: Span) -> Result<()> {
        self.prepare_context_input(span, expected);
        if !matches!(
            self.inputs.0[&span].kind,
            Some(Kind::ExclusivePlace | Kind::PendingPlace)
        ) && !matches!(
            self.resolved(expected),
            Ty::Reference {
                access: Access::Shared,
                ..
            }
        ) {
            self.expose_reference_context(actual, expected, span)?;
        }
        let input = self.inputs.0.get_mut(&span).expect("prepared input schema");
        input.actual = Some(actual.clone());
        input.expected = expected.clone();
        self.pending |= !input.done;
        if let Some(view) = input.view {
            self.facts.views.insert(span, view);
        }
        if input.done && matches!(input.kind, Some(Kind::Value)) {
            self.constrain(actual, expected, span)?;
        }
        Ok(())
    }

    pub(super) fn solve_inputs(&mut self) -> Result<bool> {
        let revision = (self.components.revision, self.numbers.revision);
        self.hint_input_producers()?;
        if revision != (self.components.revision, self.numbers.revision) {
            return Ok(true);
        }
        let kinds: Vec<_> = self
            .inputs
            .0
            .iter()
            .filter(|(_, input)| input.kind.is_none())
            .map(|(&span, input)| {
                let kind = match self.resolved(&input.expected) {
                    Ty::Reference {
                        access: Access::Shared,
                        ..
                    } => Kind::Shared { target: None },
                    Ty::Reference {
                        access: Access::Exclusive,
                        referent,
                        ..
                    } if matches!(*referent, Ty::Slice(_)) => Kind::ExclusiveSlice,
                    _ => Kind::Value,
                };
                (span, kind)
            })
            .collect();
        for (span, kind) in kinds {
            self.inputs.0.get_mut(&span).expect("prepared input").kind = Some(kind);
        }
        if self.solve_contexts()? {
            return Ok(true);
        }
        let mut values: Vec<_> = self
            .inputs
            .0
            .iter()
            .filter(|(_, input)| {
                matches!(
                    input.kind,
                    Some(Kind::Value | Kind::ExclusiveSlice | Kind::ExclusivePlace)
                )
            })
            .filter_map(|(&span, input)| {
                input
                    .actual
                    .as_ref()
                    .map(|actual| (!input.data, span, actual.clone(), input.expected.clone()))
            })
            .collect();
        values.sort_by_key(|(context, span, ..)| (*context, *span));
        let mut completed = false;
        let mut context = false;
        for (next_context, span, actual, expected) in values {
            if next_context && !context {
                if self.solve_contexts()?
                    || revision != (self.components.revision, self.numbers.revision)
                {
                    return Ok(true);
                }
                context = true;
            }
            let input = &self.inputs.0[&span];
            let actual = self.resolved(&actual);
            let expected = self.resolved(&expected);
            let projection = if matches!(input.kind, Some(Kind::ExclusivePlace)) {
                // An annotation can constrain the selected target but cannot
                // turn an exclusive descriptor place into a slot borrow.
                if matches!(actual, Ty::TypeVariable(_)) {
                    continue;
                }
                let (referent, dereference) = match &actual {
                    Ty::Reference {
                        access: Access::Exclusive,
                        referent,
                        ..
                    } => (referent.as_ref(), true),
                    _ => (&actual, false),
                };
                let Ty::Reference {
                    access,
                    origin,
                    referent: target,
                } = &expected
                else {
                    unreachable!("target leaf input")
                };
                let (referent, slice) = match (target.as_ref(), referent) {
                    (Ty::Slice(_), Ty::List(item)) => (Ty::Slice(item.clone()), true),
                    _ => (referent.clone(), false),
                };
                Some((
                    Ty::Reference {
                        access: *access,
                        origin: *origin,
                        referent: Box::new(referent),
                    },
                    View::ExclusiveBorrow { dereference, slice },
                ))
            } else if matches!(input.kind, Some(Kind::ExclusiveSlice))
                && let Ty::Reference {
                    referent: target, ..
                } = &expected
                && matches!(target.as_ref(), Ty::Slice(_))
                && let Ty::Reference {
                    access: Access::Exclusive,
                    origin,
                    referent,
                } = &actual
                && let Ty::List(item) = referent.as_ref()
            {
                Some((
                    Ty::Reference {
                        access: Access::Exclusive,
                        origin: *origin,
                        referent: Box::new(Ty::Slice(item.clone())),
                    },
                    View::ExclusiveListSlice,
                ))
            } else {
                None
            };
            self.constrain(
                projection.as_ref().map_or(&actual, |(ty, _)| ty),
                &expected,
                span,
            )?;
            let input = self.inputs.0.get_mut(&span).expect("collected input");
            if let Some((_, view)) = projection {
                input.view = Some(view);
                self.facts.views.insert(span, view);
            }
            completed |= !input.done;
            input.done = true;
            // A contextual width can make a later pattern candidate impossible.
            // Rewalk before checking that candidate's former result equation.
            if context
                && self.input_patterns_pending
                && (self.solve_contexts()?
                    || revision != (self.components.revision, self.numbers.revision))
            {
                return Ok(true);
            }
        }
        // Ordinary T inputs can independently determine the target of &T.
        if self.solve_contexts()? || revision != (self.components.revision, self.numbers.revision) {
            return Ok(true);
        }
        // Snapshot all targets together. Never resolve this snapshot again when
        // choosing a route: an earlier shared operand is not independent context.
        let targets: Vec<_> = self
            .inputs
            .0
            .iter()
            .filter(|(_, input)| {
                input.actual.is_some() && matches!(input.kind, Some(Kind::Shared { target: None }))
            })
            .map(|(&span, input)| {
                let Ty::Reference { referent, .. } = self.resolved(&input.expected) else {
                    unreachable!("frozen shared input constructor")
                };
                (span, *referent)
            })
            .collect();
        for (span, target) in targets {
            self.inputs.0.get_mut(&span).expect("collected input").kind = Some(Kind::Shared {
                target: Some(target),
            });
        }
        let shared: Vec<_> = self
            .inputs
            .0
            .iter()
            .filter_map(|(&span, input)| {
                if input.done {
                    return None;
                }
                match &input.kind {
                    Some(Kind::Shared {
                        target: Some(target),
                    }) => Some((
                        span,
                        input.actual.as_ref()?.clone(),
                        input.expected.clone(),
                        target.clone(),
                    )),
                    _ => None,
                }
            })
            .collect();
        for (span, actual, expected, target) in shared {
            let actual = self.resolved(&actual);
            if matches!(actual, Ty::TypeVariable(_)) {
                self.defer_hint(actual, expected, span);
                continue;
            }
            if self.inhabited(&actual) == Some(false) {
                self.inputs.0.get_mut(&span).expect("collected input").done = true;
                completed = true;
                continue;
            }
            let Ty::Reference {
                referent: expected_target,
                ..
            } = self.resolved(&expected)
            else {
                unreachable!("frozen shared input constructor")
            };
            let Some((view, candidate)) = select(&actual, &target) else {
                return Err(Diagnostic::new(
                    span,
                    "T001",
                    format!(
                        "expected {}, found {}",
                        self.values.program.type_name(&self.resolved(&expected)),
                        self.values.program.type_name(&actual)
                    ),
                ));
            };
            self.constrain_shape(&candidate, &expected_target, span)?;
            if let Some(view) = view {
                self.inputs.0.get_mut(&span).expect("collected input").view = Some(view);
                self.facts.views.insert(span, view);
            }
            self.inputs.0.get_mut(&span).expect("collected input").done = true;
            completed = true;
            if self.input_patterns_pending
                && revision != (self.components.revision, self.numbers.revision)
            {
                return Ok(true);
            }
        }
        Ok(completed || revision != (self.components.revision, self.numbers.revision))
    }

    fn input_sources(&self, variable: crate::ir::TypeVariable) -> Vec<Ty> {
        self.inputs
            .0
            .values()
            .filter_map(|input| {
                matches!(self.resolved(&input.expected), Ty::TypeVariable(root) if root == variable)
                    .then(|| input.actual.clone())
                    .flatten()
            })
            .collect()
    }

    fn expose_reference_context(&mut self, actual: &Ty, expected: &Ty, span: Span) -> Result<()> {
        let mut pending = vec![(actual.clone(), expected.clone())];
        let mut seen = std::collections::BTreeSet::new();
        while let Some((actual, expected)) = pending.pop() {
            let actual = self.resolved(&actual);
            let expected = self.resolved(&expected);
            if let Ty::TypeVariable(variable) = actual {
                if self.components.provisional_result(variable) && seen.insert(variable) {
                    pending.extend(
                        self.components
                            .producer_shapes(variable)
                            .into_iter()
                            .map(|ty| (ty, expected.clone())),
                    );
                } else if matches!(expected, Ty::Reference { .. }) {
                    self.infer_producer_arguments(actual, &expected, span, false)?;
                } else if seen.insert(variable) {
                    pending.extend(
                        self.input_sources(variable)
                            .into_iter()
                            .map(|ty| (ty, expected.clone())),
                    );
                }
                continue;
            }
            match (&actual, &expected) {
                (_, Ty::Reference { .. }) => {
                    self.infer_producer_arguments(actual, &expected, span, false)?
                }
                (Ty::List(a), Ty::List(b)) | (Ty::Slice(a), Ty::Slice(b)) => {
                    pending.push((*a.clone(), *b.clone()))
                }
                (Ty::Tuple(a), Ty::Tuple(b)) if a.len() == b.len() => {
                    pending.extend(a.iter().cloned().zip(b.iter().cloned()))
                }
                (Ty::Result(a, b), Ty::Result(c, d)) => {
                    pending.extend([(*a.clone(), *c.clone()), (*b.clone(), *d.clone())])
                }
                (Ty::Record(a, x), Ty::Record(b, y)) | (Ty::Enum(a, x), Ty::Enum(b, y))
                    if a == b =>
                {
                    pending.extend(x.iter().zip(y).filter_map(|(x, y)| match (x, y) {
                        (Argument::Type(x), Argument::Type(y)) => Some((x.clone(), y.clone())),
                        _ => None,
                    }));
                }
                (Ty::FunctionPointer(a), Ty::FunctionPointer(b))
                    if a.params.len() == b.params.len() =>
                {
                    pending.extend(a.params.iter().cloned().zip(b.params.iter().cloned()));
                    pending.push((a.result.clone(), b.result.clone()));
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn hint_input_producers(&mut self) -> Result<()> {
        let inputs: Vec<_> = self
            .inputs
            .0
            .iter()
            .filter_map(|(&span, input)| {
                let target = match &input.kind {
                    Some(
                        Kind::Value
                        | Kind::ExclusiveSlice
                        | Kind::ExclusivePlace
                        | Kind::PendingPlace,
                    ) => return None,
                    Some(Kind::Shared {
                        target: Some(target),
                    }) => target.clone(),
                    _ => {
                        let Ty::Reference {
                            access: Access::Shared,
                            referent,
                            ..
                        } = self.resolved(&input.expected)
                        else {
                            return None;
                        };
                        *referent
                    }
                };
                let actual = input.actual.as_ref()?;
                (!matches!(target, Ty::TypeVariable(_))).then(|| (span, actual.clone(), target))
            })
            .collect();
        for (span, actual, target) in inputs {
            let mut pending = vec![actual];
            let mut seen = std::collections::BTreeSet::new();
            while let Some(actual) = pending.pop() {
                let actual = self.resolved(&actual);
                if let Ty::TypeVariable(variable) = actual {
                    if seen.insert(variable) {
                        if matches!(variable, crate::ir::TypeVariable::Case(_)) {
                            self.infer_producer_arguments(actual, &target, span, false)?;
                        }
                        if self.components.provisional_result(variable) {
                            pending.extend(self.components.producer_shapes(variable));
                        }
                        pending.extend(self.input_sources(variable));
                    }
                } else if let Some((_, candidate)) = select(&actual, &target) {
                    // Fill source holes from a public target without asserting
                    // that its pending producer returns. This must precede scalar
                    // demands on index/control results that may instead diverge.
                    self.infer_producer_arguments(candidate.into_owned(), &target, span, false)?;
                }
            }
        }
        Ok(())
    }
}

fn select<'a>(actual: &'a Ty, target: &Ty) -> Option<(Option<View>, Cow<'a, Ty>)> {
    if let Some((depth, candidate)) = select_reference(actual, target) {
        return Some((depth.map(View::Borrow), Cow::Borrowed(candidate)));
    }
    let Ty::Slice(expected) = target else {
        return None;
    };
    let mut candidate = actual;
    let mut depth = 0;
    while let Ty::Reference { referent, .. } = candidate {
        candidate = referent;
        depth += 1;
    }
    match candidate {
        Ty::List(item) if shapes_match(item, expected) => Some((
            Some(View::ListSlice(depth)),
            Cow::Owned(Ty::Slice(item.clone())),
        )),
        _ => None,
    }
}

fn select_reference<'a>(actual: &'a Ty, target: &Ty) -> Option<(Option<usize>, &'a Ty)> {
    let immediate = matches!(target, Ty::TypeVariable(_));
    if let Ty::Reference {
        access: Access::Shared,
        referent,
        ..
    } = actual
        && (immediate || shapes_match(referent, target))
    {
        return Some((None, referent));
    }
    if immediate {
        return Some(match actual {
            Ty::Reference { referent, .. } => (Some(1), referent),
            _ => (Some(0), actual),
        });
    }
    let mut depth = 0;
    let mut candidate = actual;
    while let Ty::Reference { referent, .. } = candidate {
        candidate = referent;
        depth += 1;
        if shapes_match(candidate, target) {
            return Some((Some(depth), candidate));
        }
    }
    shapes_match(actual, target).then_some((Some(0), actual))
}

// Pure compatibility of the snapshotted public shape. Failed candidates must
// not bind components or numeric holes before the nearest target is selected.
fn shapes_match(actual: &Ty, expected: &Ty) -> bool {
    match (actual, expected) {
        (Ty::TypeVariable(_), _) | (_, Ty::TypeVariable(_)) => true,
        (Ty::NumericVariable(_), Ty::Integer(_) | Ty::Float(_) | Ty::NumericVariable(_))
        | (Ty::Integer(_) | Ty::Float(_), Ty::NumericVariable(_)) => true,
        (Ty::ByteView(_), Ty::ByteView(_)) | (Ty::TextView(_), Ty::TextView(_)) => true,
        (
            Ty::Reference {
                access: a,
                referent: x,
                ..
            },
            Ty::Reference {
                access: b,
                referent: y,
                ..
            },
        ) => a == b && shapes_match(x, y),
        (Ty::List(a), Ty::List(b)) | (Ty::Slice(a), Ty::Slice(b)) => shapes_match(a, b),
        (Ty::Tuple(a), Ty::Tuple(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| shapes_match(a, b))
        }
        (Ty::Result(a, b), Ty::Result(c, d)) => shapes_match(a, c) && shapes_match(b, d),
        (Ty::Record(a, x), Ty::Record(b, y)) | (Ty::Enum(a, x), Ty::Enum(b, y)) => {
            a == b
                && x.len() == y.len()
                && x.iter().zip(y).all(|(x, y)| match (x, y) {
                    (Argument::Type(x), Argument::Type(y)) => shapes_match(x, y),
                    (Argument::Origin(_), Argument::Origin(_)) => true,
                    _ => false,
                })
        }
        (Ty::FunctionPointer(a), Ty::FunctionPointer(b)) => {
            a.params.len() == b.params.len()
                && a.params
                    .iter()
                    .zip(&b.params)
                    .all(|(a, b)| shapes_match(a, b))
                && shapes_match(&a.result, &b.result)
        }
        _ => actual == expected,
    }
}
