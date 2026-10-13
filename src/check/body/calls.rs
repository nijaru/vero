use super::FunctionChecker;
use crate::ast;
use crate::check::typing;
use crate::ir::loans::{Access, Site, Target};
use crate::ir::{Builtin, Call, Expr, ExprKind, Passing, PlaceRoot, PreparedOperand, Tag, Ty};
use crate::source::{Diagnostic, Result, Span};

impl FunctionChecker<'_> {
    pub(super) fn constructor(&mut self, span: Span) -> Result<(Tag, Ty, Option<Ty>)> {
        let header = self.typing.constructor(span).clone();
        self.admit_type_use(&header.owner)?;
        let ty = self.inference.ty(&header.owner.application.ty);
        let payload = header.payload.map(|ty| self.inference.ty(&ty));
        Ok((header.tag, ty, payload))
    }

    pub(super) fn call(
        &mut self,
        callee: &ast::Expr,
        args: &[ast::Expr],
        span: Span,
    ) -> Result<Expr> {
        let facts = self.typing.call(span).clone();
        if let Some(application) = self.typing.optional_use(span).cloned() {
            self.admit_type_use(&application)?;
        }
        match facts {
            typing::Call::Exchange {
                builtin,
                annotation,
            } => self.exchange(builtin, annotation, args, span),
            typing::Call::Function {
                function,
                types,
                origins,
                prefix,
                receiver,
            } => {
                let receiver = receiver
                    .map(|site| self.call_receiver(callee).map(|value| (value, site)))
                    .transpose()?;
                self.function_call(function, types, origins, prefix, receiver, args, span)
            }
            typing::Call::Builtin {
                builtin,
                header,
                receiver,
            } => {
                let receiver = if receiver {
                    let mut value = self.call_receiver(callee)?;
                    while matches!(value.ty, Ty::Reference { .. }) {
                        value = self.dereference(value, span, false)?;
                    }
                    Some(value)
                } else {
                    None
                };
                self.builtin(builtin, header, receiver, args, span)
            }
            typing::Call::Constructor => {
                let (tag, ty, payload) = self.constructor(span)?;
                let payload = match payload {
                    Some(ty) => {
                        let value = self.expr(&args[0], Some(&ty))?;
                        let value = self.own(value)?;
                        if !self.program.inhabited(&value.ty) {
                            return Ok(value);
                        }
                        Some(Box::new(value))
                    }
                    None => None,
                };
                let ty = match (tag, ty, &payload) {
                    (Tag::Ok, Ty::Result(_, error), Some(payload)) => {
                        Ty::Result(Box::new(payload.ty.clone()), error)
                    }
                    (Tag::Err, Ty::Result(ok, _), Some(payload)) => {
                        Ty::Result(ok, Box::new(payload.ty.clone()))
                    }
                    (_, ty, _) => ty,
                };
                let mut borrowing = crate::ir::borrowing::Borrowing::default();
                if let Some(payload) = &payload {
                    borrowing.embed(tag.component(), &payload.borrowing);
                }
                let mut value = self.expression(ty, ExprKind::Construct { tag, payload }, span);
                value.borrowing = borrowing;
                Ok(value)
            }
        }
    }

    fn call_receiver(&mut self, callee: &ast::Expr) -> Result<Expr> {
        let callee = match &callee.kind {
            ast::ExprKind::Specialize { base, .. } => base.as_ref(),
            _ => callee,
        };
        let ast::ExprKind::Field(receiver, _) = &callee.kind else {
            unreachable!("elaborated receiver site")
        };
        self.expr_access(receiver, None, false)
    }

    pub(super) fn argument(&mut self, value: Expr, passing: Passing) -> Result<Expr> {
        let formal = value.ty.clone();
        self.argument_for(value, passing, &formal)
    }

    pub(super) fn argument_for(
        &mut self,
        mut value: Expr,
        passing: Passing,
        formal: &Ty,
    ) -> Result<Expr> {
        if !self.program.inhabited(&value.ty) {
            return Ok(value);
        }
        if passing == Passing::Take {
            // Acquire before reserving the prepared operand, just as an
            // explicit move does during source evaluation.
            value = self.own(value)?;
        }
        if passing == Passing::Exclusive
            && let Some(place) = &value.place
        {
            // Mutable passing lends current caller storage, not the readonly
            // descriptor snapshot produced while evaluating its expression.
            // Freeze reservations only after resolving these current roles.
            value.borrowing = self.contents(place, &value.ty, value.span);
        }
        if passing != Passing::Exclusive
            && value.place.is_none()
            && self.temporary_contents.contains_key(&value.span)
        {
            // Completed owned operands already have current temporary roles.
            // Expose their storage to preparation, without granting a mutable
            // source argument place or disarming cleanup before invocation.
            value.place = Some(crate::ir::Place {
                root: PlaceRoot::Temporary(value.span),
                fields: vec![],
            });
        }
        self.prepare_argument_for(
            (&value).into(),
            passing,
            formal,
            &crate::ir::capabilities::CallSite::Source(value.span),
        )?;
        // Publish the declaration-selected copy as an acquisition operation;
        // native preparation must not reload the source after later operands.
        if passing == Passing::ReadCopy {
            value = self.acquisition(value, ExprKind::Copy);
        }
        if passing.borrowed() {
            // Later operands may rebind the descriptor which supplied this
            // already-evaluated address. Keep reservations unchanged.
            self.freeze_address(&mut value);
        }
        Ok(value)
    }

    pub(super) fn prepare_argument(
        &mut self,
        value: super::inputs::Operand<'_>,
        passing: Passing,
        site: &crate::ir::capabilities::CallSite,
    ) -> Result<()> {
        self.prepare_argument_for(value, passing, value.ty, site)
    }

    pub(super) fn prepare_descriptors_for(
        &mut self,
        value: super::inputs::Operand<'_>,
        passing: Passing,
        formal: &Ty,
        site: &crate::ir::capabilities::CallSite,
    ) -> Result<()> {
        if let Some(place) = value.place {
            self.available(place, value.span)?;
            if passing == Passing::ReadCopy {
                // Receivers are resolved without reading their storage first.
                // A copied argument must perform that read before preparation.
                self.conflict(place, false, value.span)?;
            }
        }
        // Check every declared occurrence before removing inactive or
        // physically empty roles from storage access and reservations.
        let inputs = self.input_descriptors(0, passing, formal, value);
        for input in &inputs {
            if let Some(graph) = &input.family_graph {
                self.require_input_data(input, value.span);
                // Whole graph relocation is NOT exercise of every hidden root.
                // Preserve its original graph and suspension while later operands
                // run. Known descriptor leaves below explicit shells still exercise.
                let frozen = self.freeze_family_output(
                    graph,
                    value.span,
                    &crate::ir::capabilities::Port::Slot(input.source.clone()),
                );
                self.active_arguments.extend(
                    frozen
                        .positions()
                        .cloned()
                        .map(super::preparation::Preparation::Actual),
                );
            } else {
                self.require_input_data(input, value.span);
            }
        }
        for place in self.loans.places(
            self.retained_loans(
                inputs
                    .iter()
                    .filter(|input| !input.inactive)
                    .flat_map(|input| input.roots.iter().copied()),
            ),
        ) {
            self.available(&place, value.span)?;
        }
        let leaves = inputs
            .into_iter()
            .filter(|input| {
                input.family_graph.is_none() && !input.inactive && !input.roots.is_empty()
            })
            .map(|input| {
                let (_, capability) = input.ty.borrow().expect("argument descriptor");
                let access = if capability == Access::Exclusive
                    && matches!(input.passing, Passing::Take | Passing::Exclusive)
                {
                    Access::Exclusive
                } else {
                    Access::Shared
                };
                (input, access)
            })
            .collect::<Vec<_>>();
        // These descriptors coexist even when acquiring the aggregate has
        // already marked its source moved. Relocation does not unsuspend it.
        let group = leaves
            .iter()
            .map(|(input, access)| (*access, input.positions.clone()))
            .collect::<Vec<_>>();
        let permission = self.capabilities.simultaneous(&group);
        if permission == crate::check::authority::proof::Proof::no() {
            return Err(Diagnostic::new(
                value.span,
                "B002",
                "borrowed components lack simultaneous call entitlement",
            ));
        }
        if permission != crate::check::authority::proof::Proof::yes() {
            self.proofs.accesses.push(crate::check::authority::Access {
                kind: crate::check::authority::Requirement::Authority,
                permission,
                span: value.span,
            });
        }
        for (input, access) in &leaves {
            self.exercise_input(input, *access, value.span)?;
        }
        let mut positions = std::collections::BTreeSet::new();
        for (input, access) in &leaves {
            let position = crate::ir::capabilities::Position::Prepared(
                site.clone(),
                input.source.route.clone(),
            );
            self.capabilities.copy(position.clone(), &input.positions);
            self.capabilities
                .values
                .get_mut(&position)
                .expect("prepared descriptor")
                .access = *access;
            positions.insert(position);
        }
        self.active_arguments.extend(
            positions
                .into_iter()
                .map(super::preparation::Preparation::Actual),
        );

        Ok(())
    }

    pub(super) fn prepare_argument_for(
        &mut self,
        value: super::inputs::Operand<'_>,
        passing: Passing,
        formal: &Ty,
        site: &crate::ir::capabilities::CallSite,
    ) -> Result<()> {
        self.prepare_descriptors_for(value, passing, formal, site)?;
        match passing {
            Passing::Take => {}
            Passing::Exclusive => self.reserve_exclusive_operand(value, site)?,
            Passing::Shared => {
                if let Some(place) = value.place {
                    self.conflict(place, false, value.span)?;
                    let position = crate::ir::capabilities::Position::Argument(site.clone());
                    self.capabilities.seed(
                        position.clone(),
                        super::capabilities::Value {
                            loans: value.borrowing.loans().collect(),
                            supply: super::capabilities::Supply::real(),
                            access: Access::Shared,
                            places: self.physical(place),
                            derived: crate::check::authority::proof::Proof::no(),
                        },
                    );
                    self.active_arguments
                        .push(super::preparation::Preparation::Actual(position));
                }
            }
            Passing::ReadCopy => {}
        }
        Ok(())
    }

    pub(super) fn reserve_exclusive(&mut self, value: &Expr) -> Result<()> {
        self.reserve_exclusive_operand(
            value.into(),
            &crate::ir::capabilities::CallSite::Source(value.span),
        )
    }

    fn reserve_exclusive_operand(
        &mut self,
        value: super::inputs::Operand<'_>,
        site: &crate::ir::capabilities::CallSite,
    ) -> Result<()> {
        let place = value.place.ok_or_else(|| {
            Diagnostic::new(value.span, "B004", "mut argument needs writable storage")
        })?;
        match site {
            crate::ir::capabilities::CallSite::Source(_) => self.writable(place, value.span)?,
            crate::ir::capabilities::CallSite::Cleanup { .. }
            | crate::ir::capabilities::CallSite::Replacement { .. } => {
                self.destruction_storage(place, site)?;
            }
        }
        let position = crate::ir::capabilities::Position::Argument(site.clone());
        self.capabilities.seed(
            position.clone(),
            super::capabilities::Value {
                loans: value.borrowing.loans().collect(),
                supply: super::capabilities::Supply::real(),
                access: Access::Exclusive,
                places: self.physical(place),
                derived: crate::check::authority::proof::Proof::no(),
            },
        );
        self.active_arguments
            .push(super::preparation::Preparation::Actual(position));
        Ok(())
    }

    pub(super) fn invocation(
        &self,
        target: Call,
        mut args: Vec<PreparedOperand>,
        output: Ty,
        span: Span,
    ) -> Expr {
        if let Some(index) = args
            .iter()
            .position(|operand| !self.program.inhabited(&operand.value.ty))
        {
            args.truncate(index + 1);
            let terminal = args.pop().expect("diverging argument").value;
            self.expression(
                Ty::Never,
                ExprKind::Sequence {
                    prefix: args,
                    terminal: Box::new(terminal),
                },
                span,
            )
        } else {
            self.expression(
                output,
                ExprKind::Call {
                    target,
                    types: vec![],
                    origins: vec![],
                    args,
                },
                span,
            )
        }
    }

    fn builtin(
        &mut self,
        builtin: Builtin,
        header: crate::check::builtin_header::BuiltinHeader,
        receiver: Option<Expr>,
        syntax_args: &[ast::Expr],
        span: Span,
    ) -> Result<Expr> {
        let base = self.active_arguments.len();
        let mut args = Vec::new();
        if let Some(receiver) = receiver {
            let pass = header.receiver.expect("checked builtin receiver");
            let receiver = self.argument(receiver, pass)?;
            args.push(PreparedOperand {
                value: receiver,
                storage: pass.storage(),
            });
        }
        let mut stopped = args
            .iter()
            .any(|operand| !self.program.inhabited(&operand.value.ty));
        let mut isolated = None;
        for (syntax, (pass, ty)) in syntax_args.iter().zip(header.parameters) {
            if stopped && isolated.is_none() {
                isolated = Some((self.hypothetical(), args.len()));
            }
            let value = self.expr(syntax, None)?;
            let value = self.coerce(value, &ty)?;
            let value = self.argument(value, pass)?;
            stopped |= !self.program.inhabited(&value.ty);
            args.push(PreparedOperand {
                value,
                storage: pass.storage(),
            });
        }
        if let Some((scope, start)) = isolated {
            self.finish_hypothetical_operands(
                scope,
                args[start..].iter_mut().map(|operand| &mut operand.value),
                span,
            )?;
        }
        self.active_arguments.truncate(base);
        let mut expression = self.invocation(Call::Builtin(builtin), args, header.output, span);
        if let ExprKind::Call { args, .. } = &expression.kind {
            if matches!(builtin, Builtin::Push) && matches!(args[0].value.ty, Ty::List(_)) {
                let value = &args[1].value;
                let place = args[0].value.place.as_ref().expect("writable list storage");
                // Old and new members coexist. Their envelope unions possible
                // shapes without selecting one tag for all instances.
                self.insert_member_presence(place, &args[0].value.ty, &value.borrowing);
                if !value.borrowing.is_empty() {
                    if self
                        .loans
                        .temporary(self.retained_loans(value.borrowing.loans()))
                    {
                        return Err(Diagnostic::new(
                            value.span,
                            "B003",
                            "a collection cannot retain a temporary owner; bind the owner first",
                        ));
                    }
                    self.retain_origin_evidence(&value.ty, &value.borrowing, true);
                    self.validate_inference(value.span)?;
                    self.store_contents(
                        place,
                        &[crate::ir::borrowing::Component::Element],
                        &value.borrowing,
                        true,
                        value.span,
                    )?;
                }
            }
            if matches!(
                builtin,
                Builtin::View
                    | Builtin::Slice
                    | Builtin::TrySlice
                    | Builtin::AsBytes
                    | Builtin::ValidateText
                    | Builtin::TrustedTextView
            ) {
                let path = if matches!(builtin, Builtin::ValidateText | Builtin::TrySlice) {
                    vec![Tag::Ok.component()]
                } else {
                    vec![]
                };
                let owner = &args[0].value;
                let descriptor = matches!(
                    owner.ty,
                    Ty::ByteView(_) | Ty::TextView(_) | Ty::Reference { .. }
                );
                let owner_place = if descriptor {
                    None
                } else {
                    Some(owner.place.clone().unwrap_or_else(|| {
                        self.temporary_place(owner.span, &owner.ty, &owner.borrowing)
                    }))
                };
                let (target, parents) = if descriptor {
                    (None, owner.borrowing.roots().to_vec())
                } else {
                    (
                        owner_place.clone().map(Target::Storage),
                        owner_place
                            .as_ref()
                            .map_or(vec![], |place| match &place.root {
                                PlaceRoot::Through { loans, .. } => loans.clone(),
                                _ => vec![],
                            }),
                    )
                };
                let loan =
                    self.loans
                        .issue(Site::Descriptor(span), Access::Shared, target, parents);
                if let Some(crate::ir::Place {
                    root: PlaceRoot::Through { storage, .. },
                    ..
                }) = &owner_place
                {
                    self.loans.retain_storage(loan, storage.iter().copied());
                }
                let position = crate::ir::capabilities::Position::Expression(span, path.clone());
                let (physical, parents) = if descriptor {
                    let sources = owner
                        .borrowing
                        .positions_at(&[])
                        .cloned()
                        .collect::<std::collections::BTreeSet<_>>();
                    let physical = sources
                        .iter()
                        .flat_map(|source| self.capabilities.value(source).places.iter().cloned())
                        .collect();
                    (physical, sources)
                } else {
                    let parents = owner_place.as_ref().map_or_else(
                        std::collections::BTreeSet::new,
                        |place| match &place.root {
                            PlaceRoot::Through { positions, .. } => {
                                positions.iter().cloned().collect()
                            }
                            _ => std::collections::BTreeSet::new(),
                        },
                    );
                    let physical =
                        self.physical(owner_place.as_ref().expect("owned buffer storage"));
                    (physical, parents)
                };
                self.capabilities.borrow(
                    position.clone(),
                    [loan].into(),
                    Access::Shared,
                    physical,
                    &parents,
                );
                expression.borrowing.insert(path.clone(), [loan]);
                expression.borrowing.locate(&path, [position]);
            }
            if matches!(builtin, Builtin::ListAt) {
                let contents = args[0]
                    .value
                    .borrowing
                    .project(crate::ir::borrowing::Component::Element);
                expression.borrowing = self.complete_projection(&expression.ty, contents, span);
                expression.place = args[0].value.place.as_ref().map(|place| {
                    let mut place = place.clone();
                    place.fields.push(crate::ir::borrowing::Component::Element);
                    place
                });
            }
        }
        if matches!(builtin, Builtin::List)
            && matches!(expression.kind, ExprKind::Call { .. })
            && (self.program.contains_borrow(&expression.ty)
                || self.program.has_drop_hook(&expression.ty))
        {
            expression.borrowing.presence.empty_collection();
        }
        if matches!(builtin, Builtin::ListAt)
            && self.program.inhabited(&expression.ty)
            && self.program.copyable(&expression.ty)
        {
            expression = self.acquisition(expression, ExprKind::Copy);
        }
        Ok(expression)
    }
}
