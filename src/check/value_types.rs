//! Source value headers use declaration types, never storage or loan DATA.
//!
//! Keep the raw origin terms and scoped application obligations together. The
//! execution-ordered walk admits them at the actual source use; resolving a
//! constructor or member here does not establish its lifetime or permission.
use super::{
    Names, Symbol,
    methods::{Member, Owner as MemberOwner, owner},
    type_application::{Obligations, TypeApplication},
};
use crate::{
    ast,
    ir::{
        self, Builtin, CheckedProgram, FloatType, Tag, Ty,
        origins::{Origin, Owner},
    },
    source::{Diagnostic, Result, Span},
};

#[derive(Clone)]
pub(super) struct Context {
    pub expected: Ty,
    pub message: &'static str,
}

#[derive(Clone)]
pub(super) struct TypeUse {
    pub application: TypeApplication,
    pub context: Option<Context>,
    pub span: Span,
}

impl TypeUse {
    fn plain(ty: Ty, span: Span) -> Self {
        Self {
            application: TypeApplication {
                ty,
                obligations: Obligations::default(),
                arguments: Vec::new(),
                type_requirements: Vec::new(),
            },
            context: None,
            span,
        }
    }
}

#[derive(Clone)]
pub(super) struct Constructor {
    pub tag: Tag,
    pub owner: TypeUse,
    pub payload: Option<Ty>,
}

pub(super) struct Associated {
    pub member: Member,
    pub prefix: TypeUse,
}

pub(super) struct NumericPrefix {
    pub ty: Ty,
    pub application: Option<TypeUse>,
}

pub(super) fn require_fixed_constructor_origins(ty: &Ty, span: Span) -> Result<()> {
    if super::callable::free_invocation_origins(ty) {
        return Err(Diagnostic::new(
            span,
            "T010",
            "constructor values cannot capture a fresh invocation origin; use a fixed-origin pointer",
        ));
    }
    Ok(())
}

pub(super) struct ValueTypes<'a> {
    pub program: &'a CheckedProgram,
    pub names: &'a Names<'a>,
    pub module: usize,
    pub function: usize,
}

impl ValueTypes<'_> {
    pub fn local(
        &self,
        syntax: &ast::TypeExpr,
        target: Option<(crate::ir::loans::Access, Origin)>,
    ) -> Result<TypeUse> {
        Ok(TypeUse {
            application: TypeApplication::local(
                self.program,
                self.names,
                self.module,
                self.function,
                syntax,
                target,
            )?,
            context: None,
            span: syntax.span,
        })
    }

    // The lexical target is a rigid application, not a new nominal inference
    // site. In particular, an expected result cannot rebind its parameters.
    pub fn lexical_self(
        &self,
        path: &[String],
        explicit: Option<&[ast::TypeArg]>,
        span: Span,
    ) -> Result<Option<TypeUse>> {
        if path != ["Self"] {
            return Ok(None);
        }
        let ty = self
            .program
            .implementation_target(self.function)
            .ok_or_else(|| {
                Diagnostic::new(span, "N002", "Self requires an enclosing implementation")
            })?;
        if explicit.is_some() {
            return Err(Diagnostic::new(span, "T001", "Self takes no arguments"));
        }
        let mut application = TypeUse::plain(ty, span);
        application.application.obligations =
            Obligations::for_type(self.program, &application.application.ty, span)?;
        Ok(Some(application))
    }

    pub fn nominal(
        &self,
        owner: Owner,
        explicit: Option<&[ast::TypeArg]>,
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<TypeUse> {
        let application = TypeApplication::nominal(
            self.program,
            self.names,
            self.module,
            self.function,
            owner,
            explicit,
            expected,
            span,
        )?;
        Ok(TypeUse {
            application,
            context: expected.map(|expected| Context {
                expected: expected.clone(),
                message: "nominal application does not match the surrounding origin arguments",
            }),
            span,
        })
    }

    pub fn alias(
        &self,
        id: usize,
        explicit: Option<&[ast::TypeArg]>,
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<TypeUse> {
        let mut application = TypeApplication::alias(
            self.program,
            self.names,
            self.module,
            self.function,
            id,
            explicit,
            span,
        )?;
        if explicit.is_some() {
            application.obligations.extend(Obligations::for_type(
                self.program,
                &application.ty,
                span,
            )?);
        }
        Ok(TypeUse {
            application,
            context: expected.map(|expected| Context {
                expected: expected.clone(),
                message: "alias does not match the surrounding origin arguments",
            }),
            span,
        })
    }

    pub fn symbol(&self, prefix: &[String]) -> Option<Symbol> {
        let declaration = if prefix.len() == 1 {
            if let Some(declaration) = self.names.local_symbol(self.module, &prefix[0]) {
                return Some(declaration.symbol);
            }
            if !self.names.inputs[self.module]
                .imports
                .contains_key(&prefix[0])
            {
                return self.names.prelude_symbol(&prefix[0]);
            }
            None
        } else if prefix.len() == 2 {
            self.names.inputs[self.module]
                .imports
                .get(&prefix[0])
                .and_then(|module| self.names.namespace(*module).get(&prefix[1]))
                .copied()
        } else {
            None
        };
        declaration.map(|declaration| declaration.symbol)
    }

    pub fn constructor(
        &self,
        value_path: &ast::ValuePath<'_>,
        span: Span,
        expected: Option<&Ty>,
    ) -> Result<Option<Constructor>> {
        let path = value_path.names.as_slice();
        if let [name] = path
            && let Some(id) = self.names.prelude_constructor(self.module, name)
        {
            let application = self.nominal(
                Owner::Enum(id),
                value_path.arguments(1, span)?,
                expected,
                span,
            )?;
            return self.applied_constructor(application, name, span);
        }
        if path.len() == 1 && matches!(path[0].as_str(), "Ok" | "Err") {
            if !value_path.applications.is_empty() {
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
            return Ok(Some(Constructor {
                tag,
                owner: TypeUse::plain(ty.clone(), span),
                payload: Some(payload),
            }));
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
        // Lookup only recognizes a type prefix here. Ordinary value receivers
        // remain in the value namespace and are resolved by member().
        let prefix = &path[..path.len() - 1];
        let application = if let Some(application) =
            self.lexical_self(prefix, value_path.arguments_for(prefix.len()), span)?
        {
            application
        } else {
            match self.symbol(prefix) {
                Some(Symbol::Enum(id)) => {
                    self.names.symbol(self.module, prefix, span)?;
                    self.nominal(
                        Owner::Enum(id),
                        value_path.arguments_for(prefix.len()),
                        expected,
                        span,
                    )?
                }
                Some(Symbol::Alias(id)) => {
                    self.names.symbol(self.module, prefix, span)?;
                    let expected = expected.map(|mut ty| {
                        while let Ty::Reference { referent, .. } = ty {
                            ty = referent;
                        }
                        ty
                    });
                    self.alias(id, value_path.arguments_for(prefix.len()), expected, span)?
                }
                _ => return Ok(None),
            }
        };
        let name = path.last().expect("nonempty");
        if let Some(owner) = owner(&application.application.ty)
            && self.names.member(owner, name, self.module, span)?.is_some()
        {
            return Ok(None);
        }
        value_path.check_applications(&[prefix.len()], span)?;
        self.applied_constructor(application, name, span)
    }

    pub fn variant_value_access(&self, tag: Tag, span: Span) -> Result<()> {
        if let Tag::Variant { id, .. } = tag {
            let owner = &self.program.enums[id];
            if !self.names.same_module(owner.module, self.module)
                && !self.names.is_public(owner.module, &owner.name)
            {
                return Err(Diagnostic::new(
                    span,
                    "N003",
                    "variant constructor is private",
                ));
            }
        }
        Ok(())
    }

    pub fn contextual_constructor(&self, name: &str, ty: &Ty, span: Span) -> Result<Constructor> {
        self.applied_constructor(TypeUse::plain(ty.clone(), span), name, span)?
            .ok_or_else(|| Diagnostic::new(span, "T001", "a contextual case requires an enum type"))
    }

    fn applied_constructor(
        &self,
        application: TypeUse,
        name: &str,
        span: Span,
    ) -> Result<Option<Constructor>> {
        // A constructor's result context can name an identity alias's target.
        // This selects shape only; the lexical solver still equates the hole,
        // and access checking must obtain every actual origin/loan supplier.
        let ty = if matches!(application.application.ty, Ty::TypeVariable(_)) {
            application
                .context
                .as_ref()
                .map_or(&application.application.ty, |context| &context.expected)
        } else {
            &application.application.ty
        };
        if let Ty::BuiltinEnum(kind) = ty {
            let mut constructor = self.builtin_constructor(*kind, name, span)?;
            constructor.owner = application;
            return Ok(Some(constructor));
        }
        if let Ty::Result(ok, error) = ty {
            let (tag, payload) = match name {
                "Ok" => (Tag::Ok, *ok.clone()),
                "Err" => (Tag::Err, *error.clone()),
                _ => return Err(Diagnostic::new(span, "N002", "unknown Result variant")),
            };
            return Ok(Some(Constructor {
                tag,
                owner: application,
                payload: Some(payload),
            }));
        }
        let Ty::Enum(id, _) = ty else {
            return Ok(None);
        };
        let id = *id;
        let variant = self.program.enums[id]
            .variants
            .iter()
            .position(|(variant, _)| variant == name)
            .ok_or_else(|| Diagnostic::new(span, "N002", "unknown enum variant"))?;
        let payload = self.program.variant_type(ty, variant);
        Ok(Some(Constructor {
            tag: Tag::Variant { id, variant },
            owner: application,
            payload,
        }))
    }

    fn builtin_constructor(
        &self,
        kind: ir::BuiltinEnum,
        name: &str,
        span: Span,
    ) -> Result<Constructor> {
        let variant = kind.variant(name).ok_or_else(|| {
            Diagnostic::new(span, "N002", format!("unknown {} variant", kind.name()))
        })?;
        Ok(Constructor {
            tag: Tag::Builtin(variant),
            owner: TypeUse::plain(Ty::BuiltinEnum(kind), span),
            payload: variant.payload(),
        })
    }

    fn text_validation(
        &self,
        path: &ast::ValuePath<'_>,
        span: Span,
    ) -> Result<Option<(Builtin, Option<TypeUse>)>> {
        let Some((name, prefix)) = path.names.split_last() else {
            return Ok(None);
        };
        if name != "validate" {
            return Ok(None);
        }
        let application = if prefix == ["TextView"] {
            if path.arguments(prefix.len(), span)?.is_some() {
                return Err(Diagnostic::new(
                    span,
                    "T001",
                    "TextView.validate infers its origin from the input",
                ));
            }
            None
        } else if let Some(Symbol::Alias(id)) = self.symbol(prefix) {
            self.names.symbol(self.module, prefix, span)?;
            path.check_applications(&[prefix.len(), path.names.len()], span)?;
            let application = self.alias(id, path.arguments_for(prefix.len()), None, span)?;
            if !matches!(application.application.ty, Ty::TextView(_)) {
                return Ok(None);
            }
            path.check_applications(&[prefix.len()], span)?;
            Some(application)
        } else {
            return Ok(None);
        };
        Ok(Some((Builtin::ValidateText, application)))
    }

    fn numeric_prefix(
        &self,
        path: &ast::ValuePath<'_>,
        prefix: &[String],
        span: Span,
    ) -> Result<Option<NumericPrefix>> {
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
            return Ok(Some(NumericPrefix {
                ty,
                application: None,
            }));
        }
        let Some(Symbol::Alias(id)) = self.symbol(prefix) else {
            return Ok(None);
        };
        self.names.symbol(self.module, prefix, span)?;
        path.check_applications(&[prefix.len(), path.names.len()], span)?;
        let application = self.alias(id, path.arguments_for(prefix.len()), None, span)?;
        let ty = application.application.ty.clone();
        if !matches!(ty, Ty::Integer(_) | Ty::Float(_)) {
            return Ok(None);
        }
        path.check_applications(&[prefix.len()], span)?;
        Ok(Some(NumericPrefix {
            ty,
            application: Some(application),
        }))
    }

    pub fn associated_builtin(
        &self,
        value_path: &ast::ValuePath<'_>,
        callee: &ast::Expr,
    ) -> Result<Option<(Builtin, Option<TypeUse>)>> {
        let span = callee.span;
        if let Some(list) = self.list_constructor(value_path, callee)? {
            return Ok(Some((Builtin::List, Some(list))));
        }
        if let Some(validation) = self.text_validation(value_path, span)? {
            return Ok(Some(validation));
        }
        let path = value_path.names.as_slice();
        let Some((name, prefix)) = path.split_last() else {
            return Ok(None);
        };
        let Some(policy) = ir::ConversionPolicy::named(name) else {
            return Ok(None);
        };
        let Some(prefix) = self.numeric_prefix(value_path, prefix, span)? else {
            return Ok(None);
        };
        let destination = match prefix.ty {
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
        Ok(Some((
            Builtin::NumericConversion {
                destination,
                policy,
            },
            prefix.application,
        )))
    }

    fn list_constructor(
        &self,
        path: &ast::ValuePath<'_>,
        callee: &ast::Expr,
    ) -> Result<Option<TypeUse>> {
        let Some((name, prefix)) = path.names.split_last() else {
            return Ok(None);
        };
        if name != "new" || prefix.is_empty() {
            return Ok(None);
        }
        let field = match &callee.kind {
            ast::ExprKind::Bracket { base, .. } => base,
            _ => callee,
        };
        let ast::ExprKind::Field(base, _) = &field.kind else {
            unreachable!("associated member path")
        };
        let application = if prefix == ["List"] {
            self.local(&base.type_form().expect("List type prefix"), None)?
        } else if let Some(Symbol::Alias(id)) = self.symbol(prefix) {
            self.names.symbol(self.module, prefix, base.span)?;
            let application = self.alias(id, path.arguments_for(prefix.len()), None, base.span)?;
            if !matches!(application.application.ty, Ty::List(_)) {
                return Ok(None);
            }
            application
        } else {
            return Ok(None);
        };
        path.check_applications(&[prefix.len()], callee.span)?;
        Ok(Some(application))
    }

    pub fn numeric_constant(
        &self,
        path: &ast::ValuePath<'_>,
        span: Span,
    ) -> Result<Option<(Ty, u64, Option<TypeUse>)>> {
        let Some((name, prefix)) = path.names.split_last() else {
            return Ok(None);
        };
        if !matches!(name.as_str(), "MIN" | "MAX" | "INFINITY" | "NAN") {
            return Ok(None);
        }
        let Some(prefix) = self.numeric_prefix(path, prefix, span)? else {
            return Ok(None);
        };
        let bits = match (&prefix.ty, name.as_str()) {
            (Ty::Integer(kind), "MIN" | "MAX") => {
                let value = if name == "MIN" {
                    (*kind).min()
                } else {
                    (*kind).max()
                };
                value as u64 & (u64::MAX >> (64 - kind.width()))
            }
            (Ty::Float(FloatType::F32), "INFINITY") => u64::from(f32::INFINITY.to_bits()),
            (Ty::Float(FloatType::F32), "NAN") => u64::from(f32::NAN.to_bits()),
            (Ty::Float(FloatType::F64), "INFINITY") => f64::INFINITY.to_bits(),
            (Ty::Float(FloatType::F64), "NAN") => f64::NAN.to_bits(),
            _ => return Ok(None),
        };
        Ok(Some((prefix.ty, bits, prefix.application)))
    }

    pub fn associated(
        &self,
        path: &ast::ValuePath<'_>,
        callee: &ast::Expr,
        span: Span,
    ) -> Result<Option<Associated>> {
        let Some((name, prefix)) = path.names.split_last() else {
            return Ok(None);
        };
        if prefix.is_empty() {
            return Ok(None);
        }
        let primitive = MemberOwner::primitive(prefix);
        let field = if let ast::ExprKind::Bracket { base, .. } = &callee.kind {
            base.as_ref()
        } else {
            callee
        };
        let ast::ExprKind::Field(base, _) = &field.kind else {
            unreachable!("associated member path")
        };
        let type_arguments = path.arguments_for(prefix.len());
        let lexical = self.lexical_self(prefix, type_arguments, base.span)?;
        let is_self = lexical.is_some();
        let applied = if is_self {
            lexical
        } else if let Some(Symbol::Alias(id)) = self.symbol(prefix) {
            self.names.symbol(self.module, prefix, span)?;
            Some(self.alias(id, type_arguments, None, base.span)?)
        } else {
            None
        };
        let nominal = primitive
            .or_else(|| {
                applied
                    .as_ref()
                    .and_then(|prefix| owner(&prefix.application.ty))
            })
            .or_else(|| match self.symbol(prefix) {
                Some(Symbol::Record(id)) => Some(MemberOwner::Record(id)),
                Some(Symbol::Enum(id)) => Some(MemberOwner::Enum(id)),
                _ => None,
            });
        let Some(nominal) = nominal else {
            return Ok(None);
        };
        let Some(member) = self.names.member(nominal, name, self.module, span)? else {
            return Ok(None);
        };
        if primitive.is_none() && !is_self {
            self.names.symbol(self.module, prefix, span)?;
        }
        path.check_applications(&[prefix.len(), path.names.len()], span)?;
        // Prefix and function binders have distinct, real source sites.
        if is_self {
            return Ok(Some(Associated {
                member,
                prefix: applied.expect("lexically resolved Self"),
            }));
        }
        let mut ty = if let Some(ty) = applied {
            ty
        } else {
            match nominal {
                MemberOwner::Record(id) => {
                    self.nominal(Owner::Record(id), type_arguments, None, base.span)?
                }
                MemberOwner::Enum(id) => {
                    self.nominal(Owner::Enum(id), type_arguments, None, base.span)?
                }
                MemberOwner::Slice | MemberOwner::List | MemberOwner::Result => {
                    self.local(&base.type_form().expect("primitive type prefix"), None)?
                }
                MemberOwner::Bytes => {
                    if type_arguments.is_some() {
                        return Err(Diagnostic::new(
                            base.span,
                            "T001",
                            "Bytes takes no type or origin arguments",
                        ));
                    }
                    TypeUse::plain(Ty::Bytes, base.span)
                }
            }
        };
        ty.application.obligations.extend(Obligations::for_type(
            self.program,
            &ty.application.ty,
            base.span,
        )?);
        Ok(Some(Associated { member, prefix: ty }))
    }

    pub fn member(&self, ty: &Ty, name: &str, span: Span) -> Result<Option<Member>> {
        let mut ty = ty;
        while let Ty::Reference { referent, .. } = ty {
            ty = referent;
        }
        let Some(nominal) = owner(ty) else {
            return Ok(None);
        };
        let Some(member) = self.names.member(nominal, name, self.module, span)? else {
            return Ok(None);
        };
        if !member.receiver {
            return Err(Diagnostic::new(
                span,
                "T001",
                "associated function requires a type prefix",
            ));
        }
        Ok(Some(member))
    }

    pub fn field_access(&self, record: usize, field: usize, span: Span) -> Result<()> {
        let record = &self.program.records[record];
        let field = &record.fields[field];
        if !self.names.same_module(record.module, self.module) && !field.public {
            return Err(Diagnostic::new(
                span,
                "N003",
                format!("field {}.{} is private", record.name, field.name),
            ));
        }
        Ok(())
    }
}
