use super::super::passing;
use super::{FunctionChecker, Symbol, result};
use crate::ast::{self, Mode};
use crate::ir::loans::{Access, Site, Target};
use crate::ir::origins::{Origin, Owner};
use crate::ir::{self, Builtin, Call, Expr, ExprKind, Passing, PlaceRoot, Tag, Ty};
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
        let path = value_path.names.as_slice();
        if path.len() == 1 && matches!(path[0].as_str(), "Ok" | "Err") {
            if value_path.application.is_some() {
                return Err(Diagnostic::new(
                    span,
                    "T001",
                    "Ok/Err takes no origin arguments",
                ));
            }
            let Some(ty @ Ty::Result(ok, error)) = expected else {
                return Err(Diagnostic::new(
                    span,
                    "T001",
                    "Ok/Err needs a Result type from the surrounding context",
                ));
            };
            let (tag, payload) = if path[0] == "Ok" {
                (Tag::Ok, *ok.clone())
            } else {
                (Tag::Err, *error.clone())
            };
            return Ok(Some((tag, ty.clone(), Some(payload))));
        }
        if path.len() == 2
            && let Some(kind) = ir::BuiltinEnum::named(&path[0])
        {
            if value_path.arguments(1, span)?.is_some() {
                return Err(Diagnostic::new(
                    span,
                    "T001",
                    "builtin enum takes no origin arguments",
                ));
            }
            return self.builtin_constructor(kind, &path[1], span).map(Some);
        }
        if path.len() < 2 {
            return Ok(None);
        }
        // Constructor lookup only applies when the prefix names an enum;
        // ordinary values/methods remain in the value namespace.
        let prefix = &path[..path.len() - 1];
        let ty = match self.type_symbol(prefix) {
            Some(Symbol::Enum(id)) => {
                self.names.symbol(self.module, prefix, span)?;
                self.nominal_type(
                    Owner::Enum(id),
                    value_path.arguments(prefix.len(), span)?,
                    expected,
                    span,
                )?
            }
            Some(Symbol::Alias(id)) => {
                self.names.symbol(self.module, prefix, span)?;
                self.alias_value_type(
                    id,
                    value_path.arguments(prefix.len(), span)?,
                    expected,
                    span,
                )?
            }
            _ => return Ok(None),
        };
        if let Ty::BuiltinEnum(kind) = ty {
            return self
                .builtin_constructor(kind, path.last().expect("nonempty"), span)
                .map(Some);
        }
        if let Ty::Result(ok, error) = &ty {
            let (tag, payload) = match path.last().expect("nonempty").as_str() {
                "Ok" => (Tag::Ok, *ok.clone()),
                "Err" => (Tag::Err, *error.clone()),
                _ => return Err(Diagnostic::new(span, "N002", "unknown Result variant")),
            };
            return Ok(Some((tag, ty, Some(payload))));
        }
        let Ty::Enum(id, _) = &ty else {
            return Ok(None);
        };
        let id = *id;
        let variant = self.program.enums[id]
            .variants
            .iter()
            .position(|(name, _)| name == path.last().expect("nonempty"))
            .ok_or_else(|| Diagnostic::new(span, "N002", "unknown enum variant"))?;
        let payload = self.program.variant_type(&ty, variant);
        Ok(Some((Tag::Variant { id, variant }, ty, payload)))
    }

    pub(super) fn type_symbol(&self, prefix: &[String]) -> Option<Symbol> {
        let owner = if prefix.len() == 1 {
            self.names.symbols[self.module].get(&prefix[0]).copied()
        } else if prefix.len() == 2 {
            self.names.inputs[self.module]
                .imports
                .get(&prefix[0])
                .and_then(|module| self.names.symbols[*module].get(&prefix[1]))
                .copied()
        } else {
            None
        };
        owner.map(|declaration| declaration.symbol)
    }

    fn numeric_conversion(
        &mut self,
        value_path: &ast::ValuePath<'_>,
        span: Span,
    ) -> Result<Option<Builtin>> {
        let path = value_path.names.as_slice();
        let Some((name, prefix)) = path.split_last() else {
            return Ok(None);
        };
        let Some(policy) = ir::ConversionPolicy::named(name) else {
            return Ok(None);
        };
        let Some(ty) = self.numeric_prefix(value_path, prefix, span)? else {
            return Ok(None);
        };
        let destination = match ty {
            Ty::Integer(kind) if policy != ir::ConversionPolicy::Round => {
                ir::NumericType::Integer(kind)
            }
            Ty::Float(kind)
                if matches!(
                    policy,
                    ir::ConversionPolicy::Round | ir::ConversionPolicy::Try
                ) =>
            {
                ir::NumericType::Float(kind)
            }
            _ => {
                return Err(Diagnostic::new(
                    span,
                    "T001",
                    "conversion policy is not supported for this destination",
                ));
            }
        };
        Ok(Some(Builtin::NumericConversion {
            destination,
            policy,
        }))
    }

    fn numeric_prefix(
        &mut self,
        path: &ast::ValuePath<'_>,
        prefix: &[String],
        span: Span,
    ) -> Result<Option<Ty>> {
        let primitive = if let [name] = prefix {
            ir::IntegerType::named(name)
                .map(Ty::Integer)
                .or_else(|| ir::FloatType::named(name).map(Ty::Float))
        } else {
            None
        };
        if let Some(ty) = primitive {
            if path.arguments(prefix.len(), span)?.is_some() {
                return Err(Diagnostic::new(
                    span,
                    "T001",
                    format!("{} takes no origin arguments", self.program.type_name(&ty)),
                ));
            }
            return Ok(Some(ty));
        }
        let Some(Symbol::Alias(id)) = self.type_symbol(prefix) else {
            return Ok(None);
        };
        self.names.symbol(self.module, prefix, span)?;
        let ty = self.names.alias_template(self.program, id, span)?.ty;
        if !matches!(ty, Ty::Integer(_) | Ty::Float(_)) {
            return Ok(None);
        }
        self.alias_value_type(id, path.arguments(prefix.len(), span)?, Some(&ty), span)?;
        Ok(Some(ty))
    }

    pub(super) fn float_constant(
        &mut self,
        path: &ast::ValuePath<'_>,
        span: Span,
    ) -> Result<Option<Expr>> {
        let Some((name, prefix)) = path.names.split_last() else {
            return Ok(None);
        };
        if !matches!(name.as_str(), "INFINITY" | "NAN") {
            return Ok(None);
        }
        let Some(Ty::Float(kind)) = self.numeric_prefix(path, prefix, span)? else {
            return Ok(None);
        };
        let bits = match (kind, name.as_str()) {
            (ir::FloatType::F32, "INFINITY") => u64::from(f32::INFINITY.to_bits()),
            (ir::FloatType::F32, _) => u64::from(f32::NAN.to_bits()),
            (ir::FloatType::F64, "INFINITY") => f64::INFINITY.to_bits(),
            (ir::FloatType::F64, _) => f64::NAN.to_bits(),
        };
        Ok(Some(self.expression(
            Ty::Float(kind),
            ExprKind::Float(bits),
            span,
        )))
    }

    fn builtin_constructor(
        &self,
        kind: ir::BuiltinEnum,
        name: &str,
        span: Span,
    ) -> Result<(Tag, Ty, Option<Ty>)> {
        let variant = kind.variant(name).ok_or_else(|| {
            Diagnostic::new(span, "N002", format!("unknown {} variant", kind.name()))
        })?;
        Ok((Tag::Builtin(variant), Ty::BuiltinEnum(kind), None))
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
            if let Some(conversion) = self.numeric_conversion(&path, span)? {
                return self.builtin(conversion, None, args, span, expected);
            }
            if let Some((member, prefix)) = self.associated_member(&path, callee, span)? {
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
            if let Some(member) = self.value_member(&receiver.ty, method, span)? {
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
                let builtin = match method.as_str() {
                    "mul_add" => Builtin::MulAdd,
                    "len" => Builtin::Len,
                    "at" if matches!(receiver.ty, Ty::List(_)) => Builtin::ListAt,
                    "at" => Builtin::ByteAt,
                    "slice" => Builtin::Slice,
                    "view" => Builtin::View,
                    "push" => Builtin::Push,
                    "set" => Builtin::Set,
                    _ => Self::integer_method(method).ok_or_else(|| {
                        Diagnostic::new(span, "N002", format!("unknown method {method}"))
                    })?,
                };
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
            crate::ir::capabilities::CallSite::Cleanup { owner, path, .. } => {
                self.cleanup_storage(place, owner, path, value.span)?;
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
        let (output, parameters): (Ty, Vec<(Mode, Ty)>) = match builtin {
            Builtin::Replace | Builtin::Swap => {
                unreachable!("exchange has initialized-place contracts")
            }
            Builtin::NumericConversion {
                destination,
                policy,
            } => {
                let source = match policy {
                    ir::ConversionPolicy::Checked
                    | ir::ConversionPolicy::Wrapping
                    | ir::ConversionPolicy::Saturating => self.inference.integer_variable(span),
                    ir::ConversionPolicy::Truncate | ir::ConversionPolicy::TryTruncate => {
                        let ty = self.inference.numeric_variable(span);
                        assert!(self.inference.floating_number(&ty));
                        ty
                    }
                    ir::ConversionPolicy::Round | ir::ConversionPolicy::Try => {
                        self.inference.numeric_variable(span)
                    }
                };
                let output = destination.ty();
                let output = if matches!(
                    policy,
                    ir::ConversionPolicy::Try | ir::ConversionPolicy::TryTruncate
                ) {
                    result(output, Ty::BuiltinEnum(ir::BuiltinEnum::NumericError))
                } else {
                    output
                };
                (output, vec![(Mode::Read, source)])
            }
            Builtin::Bytes => (Ty::Bytes, vec![]),
            Builtin::List => match expected {
                Some(ty @ Ty::List(_)) => (ty.clone(), vec![]),
                _ => {
                    return Err(Diagnostic::new(
                        span,
                        "T001",
                        "list() requires an explicit List[T] type",
                    ));
                }
            },
            Builtin::Argument => (
                result(Ty::Bytes, Ty::BuiltinEnum(ir::BuiltinEnum::IoError)),
                vec![(Mode::Read, Ty::Integer(crate::ir::IntegerType::I64))],
            ),
            Builtin::ReadFile => (
                result(Ty::Bytes, Ty::BuiltinEnum(ir::BuiltinEnum::IoError)),
                vec![
                    (
                        Mode::Read,
                        Ty::View(Origin::inferred(self.function, span, 0)),
                    ),
                    (Mode::Read, Ty::Integer(crate::ir::IntegerType::I64)),
                ],
            ),
            Builtin::PrintView => (
                result(Ty::Unit, Ty::BuiltinEnum(ir::BuiltinEnum::IoError)),
                vec![(
                    Mode::Read,
                    Ty::View(Origin::inferred(self.function, span, 0)),
                )],
            ),
            Builtin::PrintI64 => (
                result(Ty::Unit, Ty::BuiltinEnum(ir::BuiltinEnum::IoError)),
                vec![(Mode::Read, Ty::Integer(crate::ir::IntegerType::I64))],
            ),
            _ => {
                let receiver = receiver.as_ref().expect("method receiver");
                let collection = matches!(receiver.ty, Ty::Bytes | Ty::View(_) | Ty::List(_));
                match builtin {
                    Builtin::MulAdd
                        if !self.program.inhabited(&receiver.ty)
                            || self.inference.floating_number(&receiver.ty) =>
                    {
                        let ty = if self.program.inhabited(&receiver.ty) {
                            receiver.ty.clone()
                        } else {
                            let ty = self.inference.numeric_variable(span);
                            assert!(self.inference.floating_number(&ty));
                            ty
                        };
                        (ty.clone(), vec![(Mode::Read, ty.clone()), (Mode::Read, ty)])
                    }
                    Builtin::Integer { operation, policy }
                        if !self.program.inhabited(&receiver.ty)
                            || self.inference.integer_number(&receiver.ty) =>
                    {
                        let ty = if self.program.inhabited(&receiver.ty) {
                            receiver.ty.clone()
                        } else {
                            self.inference.integer_variable(span)
                        };
                        let parameters = if operation == ir::IntegerOperation::Neg {
                            vec![]
                        } else {
                            let parameter = if matches!(
                                operation,
                                ir::IntegerOperation::Shl
                                    | ir::IntegerOperation::Shr
                                    | ir::IntegerOperation::RotateLeft
                                    | ir::IntegerOperation::RotateRight
                            ) {
                                self.inference.integer_variable(span)
                            } else {
                                ty.clone()
                            };
                            vec![(Mode::Read, parameter)]
                        };
                        let output = if policy == ir::ArithmeticPolicy::Try {
                            result(ty, Ty::BuiltinEnum(ir::BuiltinEnum::NumericError))
                        } else {
                            ty
                        };
                        (output, parameters)
                    }
                    Builtin::Len if collection => {
                        (Ty::Integer(crate::ir::IntegerType::U64), vec![])
                    }
                    Builtin::ByteAt if matches!(receiver.ty, Ty::Bytes | Ty::View(_)) => (
                        Ty::Integer(crate::ir::IntegerType::I64),
                        vec![(Mode::Read, Ty::Integer(crate::ir::IntegerType::U64))],
                    ),
                    Builtin::ListAt => {
                        let Ty::List(item) = &receiver.ty else {
                            unreachable!("resolved list element access requires a List")
                        };
                        (
                            *item.clone(),
                            vec![(Mode::Read, Ty::Integer(crate::ir::IntegerType::U64))],
                        )
                    }
                    Builtin::Slice if matches!(receiver.ty, Ty::Bytes | Ty::View(_)) => (
                        Ty::View(Origin::inferred(self.function, span, 0)),
                        vec![
                            (Mode::Read, Ty::Integer(crate::ir::IntegerType::U64)),
                            (Mode::Read, Ty::Integer(crate::ir::IntegerType::U64)),
                        ],
                    ),
                    Builtin::View if receiver.ty == Ty::Bytes => {
                        (Ty::View(Origin::inferred(self.function, span, 0)), vec![])
                    }
                    Builtin::Push if matches!(receiver.ty, Ty::Bytes | Ty::List(_)) => (
                        Ty::Unit,
                        vec![(
                            Mode::Take,
                            match &receiver.ty {
                                Ty::List(item) => *item.clone(),
                                _ => Ty::Integer(crate::ir::IntegerType::I64),
                            },
                        )],
                    ),
                    Builtin::Set if receiver.ty == Ty::Bytes => (
                        Ty::Unit,
                        vec![
                            (Mode::Read, Ty::Integer(crate::ir::IntegerType::U64)),
                            (Mode::Read, Ty::Integer(crate::ir::IntegerType::I64)),
                        ],
                    ),
                    _ => {
                        return Err(Diagnostic::new(
                            span,
                            "T001",
                            "method is not supported on this type",
                        ));
                    }
                }
            }
        };
        if parameters.len() != syntax_args.len() {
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
            let mode = if matches!(builtin, Builtin::Push | Builtin::Set) {
                Mode::Mut
            } else {
                Mode::Read
            };
            let pass = passing(self.program, mode, &receiver.ty);
            let receiver = self.argument(receiver, pass)?;
            args.push(receiver);
            passes.push(pass);
        }
        let mut stopped = args.iter().any(|value| !self.program.inhabited(&value.ty));
        let mut isolated = None;
        for (syntax, (mode, ty)) in syntax_args.iter().zip(parameters) {
            if stopped && isolated.is_none() {
                isolated = Some((self.hypothetical(), args.len()));
            }
            let pass = passing(self.program, mode, &ty);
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
        let mut expression = self.invocation(Call::Builtin(builtin), args, passes, output, span);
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
