use super::{FunctionChecker, Symbol};
use crate::ast;
use crate::check::builtin_header::BuiltinHeader;
use crate::ir::loans::{Access, Site, Target};
use crate::ir::{Builtin, Call, Expr, ExprKind, Passing, PlaceRoot, Tag, Ty};
use crate::source::{Diagnostic, Result, Span};

impl FunctionChecker<'_> {
    pub(super) fn tags(&self, ty: &Ty, span: Span) -> Result<Vec<Tag>> {
        match ty {
            Ty::Result(ok, error) => Ok([(Tag::Ok, ok), (Tag::Err, error)]
                .into_iter()
                .filter(|(_, ty)| self.program.inhabited(ty))
                .map(|(tag, _)| tag)
                .collect()),
            Ty::Enum(id, _) => Ok((0..self.program.enums[*id].variants.len())
                .filter(|&variant| {
                    self.program
                        .variant_type(ty, variant)
                        .as_ref()
                        .is_none_or(|payload| self.program.inhabited(payload))
                })
                .map(|variant| Tag::Variant { id: *id, variant })
                .collect()),
            Ty::BuiltinEnum(kind) => {
                Ok(kind.variants().iter().copied().map(Tag::Builtin).collect())
            }
            _ if !self.program.inhabited(ty) => Ok(vec![]),
            _ => Err(Diagnostic::new(
                span,
                "T001",
                "match requires a Result or enum",
            )),
        }
    }

    pub(super) fn constructor(
        &mut self,
        value_path: &ast::ValuePath<'_>,
        span: Span,
        expected: Option<&Ty>,
    ) -> Result<Option<(Tag, Ty, Option<Ty>)>> {
        let Some(header) = self.value_types().constructor(value_path, span, expected)? else {
            return Ok(None);
        };
        self.admit_type_use(&header.owner)?;
        let ty = self.inference.ty(&header.owner.application.ty);
        let payload = header.payload.map(|ty| self.inference.ty(&ty));
        Ok(Some((header.tag, ty, payload)))
    }

    pub(super) fn call(
        &mut self,
        callee: &ast::Expr,
        args: &[ast::Expr],
        span: Span,
        expected: Option<&Ty>,
    ) -> Result<Expr> {
        if let Some(path) = callee.path()
            && self.flow.local(callee).is_none()
        {
            if path.names.len() == 1 {
                let primitive = match path.names[0].as_str() {
                    "replace" => Some(Builtin::Replace),
                    "swap" => Some(Builtin::Swap),
                    _ => None,
                };
                if let Some(primitive) = primitive {
                    return self.exchange(primitive, path.arguments(1, span)?, args, span);
                }
            }
            if let Some((conversion, application)) = self.value_types().conversion(&path, span)? {
                if let Some(application) = application {
                    self.admit_type_use(&application)?;
                }
                return self.builtin(conversion, None, args, span, expected);
            }
            if let Some(header) = self.value_types().associated(&path, callee, span)? {
                self.admit_type_use(&header.prefix)?;
                let prefix = self.inference.ty(&header.prefix.application.ty);
                let member = header.member;
                let explicit = path
                    .application
                    .as_ref()
                    .filter(|application| application.prefix == path.names.len())
                    .map(|application| application.arguments);
                return self.function_call(
                    member.function,
                    explicit,
                    Some(prefix),
                    None,
                    args,
                    span,
                );
            }
            if let Some((tag, ty, payload)) = self.constructor(&path, span, expected)? {
                let payload = match (payload, args) {
                    (Some(ty), [syntax]) => {
                        let value = self.expr(syntax, Some(&ty))?;
                        let value = self.own(value)?;
                        if !self.program.inhabited(&value.ty) {
                            return Ok(value);
                        }
                        Some(Box::new(value))
                    }
                    (None, []) => None,
                    _ => {
                        return Err(Diagnostic::new(
                            span,
                            "T001",
                            "wrong number of variant arguments",
                        ));
                    }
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
                return Ok(value);
            }
            if path.names.len() == 1
                && path.application.is_none()
                && let Some(builtin) = match path.names[0].as_str() {
                    "bytes" => Some(Builtin::Bytes),
                    "list" => Some(Builtin::List),
                    "argument" => Some(Builtin::Argument),
                    "read_file" => Some(Builtin::ReadFile),
                    "print_view" => Some(Builtin::PrintView),
                    "print_i64" => Some(Builtin::PrintI64),
                    _ => None,
                }
            {
                return self.builtin(builtin, None, args, span, expected);
            }
            if let Ok(Symbol::Function(id)) = self.names.symbol(self.module, &path.names, span) {
                return self.function_call(
                    id,
                    path.arguments(path.names.len(), span)?,
                    None,
                    None,
                    args,
                    span,
                );
            }
            // Resolve again to preserve a meaningful unknown/private error.
            if path.names.len() <= 2
                && (path.names.len() == 1
                    || self.names.inputs[self.module]
                        .imports
                        .contains_key(&path.names[0]))
            {
                self.names.symbol(self.module, &path.names, span)?;
                return Err(Diagnostic::new(span, "T001", "declaration is not callable"));
            }
        }
        let (method_callee, explicit) =
            if let ast::ExprKind::Specialize { base, arguments } = &callee.kind {
                (base.as_ref(), Some(arguments.as_slice()))
            } else {
                (callee, None)
            };
        if let ast::ExprKind::Field(receiver, method) = &method_callee.kind {
            let mut receiver = self.expr_access(receiver, None, false)?;
            if let Some(member) = self.value_types().member(&receiver.ty, method, span)? {
                // The adjustment is a distinct expression site from the call
                // and the source receiver (which may itself create a loan).
                return self.function_call(
                    member.function,
                    explicit,
                    None,
                    Some((receiver, method_callee.span)),
                    args,
                    span,
                );
            }
            if explicit.is_none() {
                while matches!(receiver.ty, Ty::Reference { .. }) {
                    receiver = self.dereference(receiver, span, false)?;
                }
                let builtin = BuiltinHeader::method(&receiver.ty, method, span)?;
                return self.builtin(builtin, Some(receiver), args, span, expected);
            }
        }
        if callee.path().is_some_and(|path| path.application.is_some())
            || matches!(callee.kind, ast::ExprKind::Specialize { .. })
        {
            return Err(Diagnostic::new(
                span,
                "T010",
                "explicit origin arguments require a resolved function or type",
            ));
        }
        Err(Diagnostic::new(
            span,
            "T010",
            "only resolved functions and methods are callable",
        ))
    }

    pub(super) fn argument(&mut self, mut value: Expr, passing: Passing) -> Result<Expr> {
        if !self.program.inhabited(&value.ty) {
            return Ok(value);
        }
        self.prepare_argument(
            (&value).into(),
            passing,
            &crate::ir::capabilities::CallSite::Source(value.span),
        )?;
        // ReadCopy ABI values are evaluated now, not from the mutable source
        // slot after later operands have run.
        if passing == Passing::ReadCopy {
            value.borrowing = self.freeze_value(&value.borrowing, value.span);
        }
        if passing == Passing::Take {
            self.own(value)
        } else {
            Ok(value)
        }
    }

    pub(super) fn prepare_argument(
        &mut self,
        value: super::inputs::Operand<'_>,
        passing: Passing,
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
        for place in self
            .loans
            .places(self.retained_loans(value.borrowing.loans()))
        {
            self.available(&place, value.span)?;
        }
        if !value.borrowing.is_empty() {
            let leaves = self
                .input_descriptors(0, passing, value.ty, value)
                .into_iter()
                .filter(|input| !input.roots.is_empty())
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
            self.active_arguments.extend(positions);
        }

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
                            supplied: true,
                            access: Access::Shared,
                            places: self.physical(place),
                            derived: crate::check::authority::proof::Proof::no(),
                        },
                    );
                    self.active_arguments.push(position);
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
                supplied: true,
                access: Access::Exclusive,
                places: self.physical(place),
                derived: crate::check::authority::proof::Proof::no(),
            },
        );
        self.active_arguments.push(position);
        Ok(())
    }

    pub(super) fn invocation(
        &self,
        target: Call,
        mut args: Vec<Expr>,
        mut passes: Vec<Passing>,
        output: Ty,
        span: Span,
    ) -> Expr {
        if let Some(index) = args
            .iter()
            .position(|value| !self.program.inhabited(&value.ty))
        {
            args.truncate(index + 1);
            let terminal = args.pop().expect("diverging argument");
            passes.truncate(index);
            self.expression(
                Ty::Never,
                ExprKind::Sequence {
                    prefix: args,
                    passes,
                    terminal: Box::new(terminal),
                },
                span,
            )
        } else {
            self.expression(
                output,
                ExprKind::Call {
                    target,
                    origins: vec![],
                    args,
                    passes,
                },
                span,
            )
        }
    }

    fn builtin(
        &mut self,
        builtin: Builtin,
        receiver: Option<Expr>,
        syntax_args: &[ast::Expr],
        span: Span,
        expected: Option<&Ty>,
    ) -> Result<Expr> {
        let header = BuiltinHeader::new(
            self.program,
            &mut self.inference.numbers,
            self.function,
            builtin,
            receiver.as_ref().map(|value| &value.ty),
            expected,
            span,
        )?;
        if header.parameters.len() != syntax_args.len() {
            return Err(Diagnostic::new(
                span,
                "T001",
                "wrong number of builtin arguments",
            ));
        }
        let base = self.active_arguments.len();
        let mut args = Vec::new();
        let mut passes = Vec::new();
        if let Some(receiver) = receiver {
            let pass = header.receiver.expect("checked builtin receiver");
            let receiver = self.argument(receiver, pass)?;
            args.push(receiver);
            passes.push(pass);
        }
        let mut stopped = args.iter().any(|value| !self.program.inhabited(&value.ty));
        let mut isolated = None;
        for (syntax, (pass, ty)) in syntax_args.iter().zip(header.parameters) {
            if stopped && isolated.is_none() {
                isolated = Some((self.hypothetical(), args.len()));
            }
            let value = self.expr(syntax, Some(&ty))?;
            let value = self.argument(value, pass)?;
            stopped |= !self.program.inhabited(&value.ty);
            args.push(value);
            passes.push(pass);
        }
        if let Some((scope, start)) = isolated {
            self.finish_hypothetical_operands(scope, &mut args[start..], span)?;
        }
        self.active_arguments.truncate(base);
        let mut expression =
            self.invocation(Call::Builtin(builtin), args, passes, header.output, span);
        if let ExprKind::Call { args, .. } = &expression.kind {
            if matches!(builtin, Builtin::Push)
                && matches!(args[0].ty, Ty::List(_))
                && !args[1].borrowing.is_empty()
            {
                let value = &args[1];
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
                let place = args[0].place.as_ref().expect("writable list storage");
                self.store_contents(
                    place,
                    &[crate::ir::borrowing::Component::Element],
                    &value.borrowing,
                    true,
                    value.span,
                )?;
            }
            if matches!(builtin, Builtin::View | Builtin::Slice)
                && matches!(expression.ty, Ty::View(_))
            {
                let owner = &args[0];
                let owner_place = if matches!(owner.ty, Ty::View(_)) {
                    None
                } else {
                    Some(owner.place.clone().unwrap_or_else(|| {
                        self.temporary_place(owner.span, &owner.ty, &owner.borrowing)
                    }))
                };
                let (target, parents) = if matches!(owner.ty, Ty::View(_)) {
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
                let position = crate::ir::capabilities::Position::Expression(span, vec![]);
                let (physical, parents) = if matches!(owner.ty, Ty::View(_)) {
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
                self.capabilities
                    .borrow(position.clone(), Access::Shared, physical, &parents);
                expression.borrowing.insert(vec![], [loan]);
                expression.borrowing.locate(&[], [position]);
            }
            if matches!(builtin, Builtin::ListAt) {
                let contents = args[0]
                    .borrowing
                    .project(crate::ir::borrowing::Component::Element);
                expression.borrowing = self.complete_projection(&expression.ty, contents, span);
                expression.place = args[0].place.as_ref().map(|place| {
                    let mut place = place.clone();
                    place.fields.push(crate::ir::borrowing::Component::Element);
                    place
                });
            }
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
