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
                    Some(self.call_receiver(callee)?)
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

    pub(super) fn own_argument(&mut self, value: Expr, formal: &Ty) -> Result<Expr> {
        if !self.program.inhabited(&value.ty) {
            return Ok(value);
        }
        let mut value = self.own(value)?;
        if value.place.is_none() && self.temporary_contents.contains_key(&value.span) {
            // Keep acquired owners registered until invocation or abandoned
            // preparation cleanup; their current roles are still observable.
            value.place = Some(crate::ir::Place {
                root: PlaceRoot::Temporary(value.span),
                fields: vec![],
            });
        }
        self.prepare_owned_operand(
            (&value).into(),
            formal,
            &crate::ir::capabilities::CallSite::Source(value.span),
        )?;
        Ok(value)
    }

    pub(super) fn prepare_descriptors_for(
        &mut self,
        value: super::inputs::Operand<'_>,
        passing: Passing,
        formal: &Ty,
        site: &crate::ir::capabilities::CallSite,
    ) -> Result<()> {
        self.prepare_call_inputs(
            value,
            passing,
            formal,
            site,
            super::preparation::CallEntitlement::ReferentContents,
        )
    }

    pub(super) fn prepare_call_reference(
        &mut self,
        value: super::inputs::Operand<'_>,
        formal: &Ty,
        site: &crate::ir::capabilities::CallSite,
        entitlement: super::preparation::CallEntitlement,
    ) -> Result<()> {
        self.prepare_call_inputs(value, Passing::Take, formal, site, entitlement)
    }

    fn prepare_call_inputs(
        &mut self,
        value: super::inputs::Operand<'_>,
        passing: Passing,
        formal: &Ty,
        site: &crate::ir::capabilities::CallSite,
        entitlement: super::preparation::CallEntitlement,
    ) -> Result<()> {
        if let Some(place) = value.place {
            self.available(place, value.span)?;
        }
        // Check every declared occurrence before removing inactive or
        // physically empty roles from storage access and reservations.
        let mut inputs = self.input_descriptors(0, passing, formal, value);
        if matches!(
            entitlement,
            super::preparation::CallEntitlement::InitializedStorage
        ) {
            assert!(formal.borrow().is_some(), "exchange reference contract");
            inputs.retain(|input| input.source.route.is_empty());
        }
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
        // Guards protect storage independently of Q, including between fields
        // of an acquired owner whose original local holders have ended.
        for (input, access) in &leaves {
            let conflict = leaves.iter().any(|(holder, _)| {
                !input.source.incompatible(&holder.source)
                    && self.descriptor_guard_conflict(&input.positions, &holder.positions)
            });
            if *access == Access::Exclusive && conflict {
                return Err(Diagnostic::new(
                    value.span,
                    "B002",
                    "live child protects borrowed descriptor storage",
                ));
            }
        }
        // These descriptors coexist even when acquiring the aggregate has
        // already marked its source moved. Relocation does not unsuspend it.
        let group = leaves
            .iter()
            .map(|(input, access)| (*access, input.positions.clone()))
            .collect::<Vec<_>>();
        let permission = self.capabilities.simultaneous_when(&group, |left, right| {
            !leaves[left].0.source.incompatible(&leaves[right].0.source)
        });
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

    pub(super) fn prepare_owned_operand(
        &mut self,
        value: super::inputs::Operand<'_>,
        formal: &Ty,
        site: &crate::ir::capabilities::CallSite,
    ) -> Result<()> {
        self.prepare_descriptors_for(value, Passing::Take, formal, site)?;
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
        let mut formal = Vec::new();
        if let Some(receiver) = receiver {
            let ty = header.receiver.as_ref().expect("checked builtin receiver");
            let receiver = self.prepare_receiver(receiver, ty, span)?;
            let receiver = match receiver {
                super::preparation::CallOperand::Value(value) => {
                    let value = self.coerce(*value, ty)?;
                    super::preparation::CallOperand::Value(Box::new(self.own_argument(value, ty)?))
                }
                pending => pending,
            };
            args.push(receiver);
            formal.push(ty.clone());
        }
        let mut stopped = args
            .iter()
            .any(|operand| !self.program.inhabited(&self.call_operand_type(operand).0));
        let mut isolated = None;
        for (syntax, ty) in syntax_args.iter().zip(&header.parameters) {
            if stopped && isolated.is_none() {
                isolated = Some((self.hypothetical(), args.len()));
            }
            let value = if let ast::ExprKind::Borrow {
                exclusive: true,
                place,
            } = &syntax.kind
            {
                let address = self.expr_access(place, None, false)?;
                self.reserve_call_address(address, syntax.span, false)?
            } else {
                super::preparation::CallOperand::Value(Box::new(self.expr(syntax, None)?))
            };
            let (actual, source) = self.call_operand_type(&value);
            if self.program.inhabited(&actual)
                && !self.compatible_contents(&actual, &Default::default(), ty, false)
            {
                return Err(self.mismatch(source, &actual, ty));
            }
            let value = match value {
                super::preparation::CallOperand::Value(value) => {
                    let value = self.coerce(*value, ty)?;
                    super::preparation::CallOperand::Value(Box::new(self.own_argument(value, ty)?))
                }
                pending => pending,
            };
            stopped |= !self.program.inhabited(&actual);
            args.push(value);
            formal.push(ty.clone());
        }
        let mut args = self.unpack_call_operands(base, args);
        if let Some((scope, start)) = isolated {
            self.finish_hypothetical_operands(
                scope,
                args[start..].iter_mut().map(|operand| &mut operand.value),
                span,
            )?;
        }
        if !stopped {
            self.activate_call_operands(
                &mut args,
                &formal,
                super::preparation::CallEntitlement::ReferentContents,
            )?;
            for (index, (argument, ty)) in args.iter().zip(&formal).enumerate() {
                for input in
                    self.input_descriptors(index, Passing::Take, ty, (&argument.value).into())
                {
                    if let Some((origin, _)) = input.ty.borrow() {
                        self.inference.supply(origin, input.roots);
                    }
                }
            }
            self.validate_inference(span)?;
            args = args
                .into_iter()
                .zip(&formal)
                .map(|(operand, ty)| self.coerce_call_operand(operand, ty))
                .collect::<Result<Vec<_>>>()?;
        }
        self.active_arguments.truncate(base);
        let mut expression = self.invocation(Call::Builtin(builtin), args, header.output, span);
        if let ExprKind::Call { args, .. } = &expression.kind {
            if matches!(builtin, Builtin::Push)
                && let Ty::Reference { referent, .. } = &args[0].value.ty
                && matches!(referent.as_ref(), Ty::List(_))
            {
                let value = &args[1].value;
                let place = self.referent_place(&args[0].value);
                let place = &place;
                // Old and new members coexist. Their envelope unions possible
                // shapes without selecting one tag for all instances.
                self.insert_member_presence(place, referent, &value.borrowing);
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
                    self.loans
                        .places(self.loans.storage_guards([loan]))
                        .into_iter()
                        .collect(),
                    Access::Shared,
                    physical,
                    &parents,
                );
                expression.borrowing.insert(path.clone(), [loan]);
                expression.borrowing.locate(&path, [position]);
            }
            if matches!(builtin, Builtin::ListAt) {
                let mut place = self.referent_place(&args[0].value);
                place.fields.push(crate::ir::borrowing::Component::Element);
                expression.borrowing = self.contents(&place, &expression.ty, span);
                expression.place = Some(place);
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
