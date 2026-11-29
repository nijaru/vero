use super::{Names, parameters::Scope, result};
use crate::ast::{self, TypeArg, TypeExprKind};
use crate::ir::{
    Ty,
    loans::Access,
    origins::{Origin, Owner},
    parameters::{Argument, Parameter},
};
use crate::source::{Diagnostic, Result, Span};

#[derive(Clone, Copy)]
pub(super) enum Position {
    Input,
    Output,
    Local,
    Declaration,
}

impl Names<'_> {
    #[expect(
        clippy::too_many_arguments,
        reason = "a declaration application needs its lexical and type contexts"
    )]
    pub(super) fn type_arguments(
        &self,
        program: &crate::ir::CheckedProgram,
        module: usize,
        owner: Owner,
        arguments: Option<&[TypeArg]>,
        scope: &mut Scope,
        position: Position,
        span: Span,
    ) -> Result<super::aliases::Arguments> {
        let parameters = program.parameters(owner);
        // Choose a mapping before resolving any argument. A written origin
        // selects the declaration-ordered mixed vector; otherwise origins have no written
        // slots. Nested origins inside a type do not select the mixed vector.
        let explicit_origins = arguments.is_some_and(|arguments| {
            arguments
                .iter()
                .any(|arg| matches!(arg, TypeArg::Origin(_)))
        });
        let type_count = parameters
            .order
            .iter()
            .filter(|parameter| matches!(parameter, Parameter::Type(_)))
            .count();
        let expected = if explicit_origins {
            parameters.order.len()
        } else {
            type_count
        };
        let required = if scope.infers_types(position) {
            0
        } else if explicit_origins {
            parameters
                .order
                .iter()
                .rposition(|parameter| matches!(parameter, Parameter::Type(_)))
                .map_or(0, |index| index + 1)
        } else {
            type_count
        };
        let written = arguments.map_or(0, |arguments| arguments.len());
        if written < required || written > expected {
            return Err(Diagnostic::new(
                span,
                "T001",
                "wrong number of declaration arguments",
            ));
        }
        // Allocate call variables before elaboration removes omitted origin
        // slots. Nested alias/nominal holes retain their own inference sites.
        let type_hole = |scope: &Scope, slot, index, site| match owner {
            Owner::Function(_) => Ty::TypeVariable(crate::ir::TypeVariable::Call(span, index)),
            _ => scope.inferred_argument(site, slot),
        };
        let (values, retained): (Vec<Argument>, Vec<Ty>) = scope.arguments(|scope| {
            let mut written = arguments.unwrap_or(&[]).iter();
            parameters
                .order
                .iter()
                .enumerate()
                .map(|(slot, parameter)| {
                    let argument = if arguments.is_some()
                        && (explicit_origins || matches!(parameter, Parameter::Type(_)))
                    {
                        written.next()
                    } else {
                        None
                    };
                    match (argument, parameter) {
                        (None, Parameter::Type(index)) => {
                            Ok(Argument::Type(type_hole(scope, slot, *index, span)))
                        }
                        (None, Parameter::Origin(_)) if matches!(position, Position::Local) => {
                            Ok(Argument::Origin(scope.inferred_origin(span, slot)))
                        }
                        (None, Parameter::Origin(_)) => {
                            scope.resolve(None, span, position).map(Argument::Origin)
                        }
                        (Some(TypeArg::Type(syntax)), Parameter::Type(index)) => {
                            let hole = matches!(&syntax.kind, TypeExprKind::Named { path, args }
                                if path == &["_"] && args.is_none());
                            let ty = if hole && scope.infers_types(position) {
                                type_hole(scope, slot, *index, syntax.span)
                            } else {
                                self.type_in(program, module, syntax, scope, position)?
                            };
                            super::well_formed::requirements(program, &ty, &mut scope.requirements);
                            Ok(Argument::Type(ty))
                        }
                        (Some(TypeArg::Origin(origin)), Parameter::Origin(_)) => scope
                            .resolve(Some(origin), origin.span, position)
                            .map(Argument::Origin),
                        (Some(TypeArg::Type(ty)), Parameter::Origin(_)) => Err(Diagnostic::new(
                            ty.span,
                            "T001",
                            "expected an origin argument",
                        )),
                        (Some(TypeArg::Origin(origin)), Parameter::Type(_)) => Err(
                            Diagnostic::new(origin.span, "T001", "expected a type argument"),
                        ),
                    }
                })
                .collect()
        })?;
        if matches!(owner, Owner::Record(_) | Owner::Enum(_)) {
            let substitution = crate::ir::parameters::Substitution::new(owner, parameters, &values);
            let mut nodes = 1usize;
            let mut charge = |count: Option<usize>| -> Result<()> {
                nodes = count
                    .and_then(|count| nodes.checked_add(count))
                    .filter(|count| *count <= super::aliases::MAX_EXPANDED_NODES)
                    .ok_or_else(|| super::aliases::size_limit(span))?;
                Ok(())
            };
            // The output application and retained validation terms both exist.
            for argument in &values {
                if let Argument::Type(ty) = argument {
                    let count = substitution.node_count(ty, super::aliases::MAX_EXPANDED_NODES);
                    charge(count)?;
                    charge(count)?;
                }
            }
            for ty in &retained {
                charge(substitution.node_count(ty, super::aliases::MAX_EXPANDED_NODES))?;
            }
            let requirements = match owner {
                Owner::Record(id) => &program.records[id].type_requirements,
                Owner::Enum(id) => &program.enums[id].type_requirements,
                _ => unreachable!(),
            };
            for required in requirements {
                charge(substitution.node_count(required.ty(), super::aliases::MAX_EXPANDED_NODES))?;
            }
        }
        Ok(super::aliases::Arguments { values, retained })
    }

    pub(super) fn type_in(
        &self,
        program: &crate::ir::CheckedProgram,
        module: usize,
        syntax: &ast::TypeExpr,
        origins: &mut Scope,
        position: Position,
    ) -> Result<Ty> {
        let ty = match &syntax.kind {
            TypeExprKind::Tuple(items) => {
                if items.is_empty() {
                    Ty::Unit
                } else {
                    Ty::Tuple(
                        items
                            .iter()
                            .map(|item| self.type_in(program, module, item, origins, position))
                            .collect::<Result<_>>()?,
                    )
                }
            }
            TypeExprKind::FunctionPointer { .. } => {
                self.pointer_type(program, module, syntax, origins, position)?
            }
            TypeExprKind::Reference {
                origin,
                exclusive,
                referent,
            } => {
                let origin = origins.resolve(origin.as_ref(), syntax.span, position)?;
                let referent = self.type_in(program, module, referent, origins, position)?;
                origins.require_type_outlives(&referent, origin);

                Ty::Reference {
                    origin,
                    access: if *exclusive {
                        Access::Exclusive
                    } else {
                        Access::Shared
                    },
                    referent: Box::new(referent),
                }
            }
            TypeExprKind::Named { path, args } => {
                if path.first().is_some_and(|name| name == "Self")
                    && let Some(self_type) = &origins.self_type
                {
                    let ty = match path.as_slice() {
                        [_] => Some(self_type),
                        [_, member] => origins.associated_types.get(member),
                        _ => None,
                    };
                    return match (ty, args) {
                        (Some(ty), None) => Ok(ty.clone()),
                        (Some(_), Some(_)) => Err(Diagnostic::new(
                            syntax.span,
                            "T001",
                            "Self and ordinary associated types take no arguments",
                        )),
                        _ => Err(Diagnostic::new(
                            syntax.span,
                            "N002",
                            "unknown associated type",
                        )),
                    };
                }
                let explicit = args.as_deref();
                let args = explicit.unwrap_or(&[]);
                let type_arg = |index: usize, origins: &mut Scope| -> Result<Ty> {
                    match args.get(index) {
                        Some(TypeArg::Type(ty)) => {
                            let hole = matches!(&ty.kind, TypeExprKind::Named { path, args }
                                if path == &["_"] && args.is_none());
                            if hole && origins.infers_types(position) {
                                Ok(origins.inferred_argument(ty.span, index))
                            } else {
                                self.type_in(program, module, ty, origins, position)
                            }
                        }
                        Some(TypeArg::Origin(name)) => Err(Diagnostic::new(
                            name.span,
                            "T001",
                            "expected a type argument, not an origin",
                        )),
                        None => {
                            // Arity validation permits an omitted suffix only
                            // in a local inference context.
                            Ok(origins.inferred_argument(syntax.span, index))
                        }
                    }
                };
                if let [name] = path.as_slice() {
                    if let Some(parameter) = origins.type_parameter(name) {
                        if explicit.is_some() {
                            return Err(Diagnostic::new(
                                syntax.span,
                                "T001",
                                "a type parameter takes no arguments",
                            ));
                        }
                        return Ok(Ty::Parameter(parameter));
                    }
                    if name == "_" {
                        return Err(Diagnostic::new(
                            syntax.span,
                            "T001",
                            "type inference is not allowed in this position; write a type",
                        ));
                    }
                }
                let required = match path.as_slice() {
                    [name] if matches!(name.as_str(), "List" | "Slice") => Some(1),
                    [name] if name == "Result" => Some(2),
                    _ => None,
                };
                if required.is_some_and(|required| {
                    args.len() > required
                        || (!origins.infers_types(position) && args.len() != required)
                }) {
                    return Err(Diagnostic::new(
                        syntax.span,
                        "T001",
                        "wrong number of type arguments",
                    ));
                }
                match path.as_slice() {
                    [name]
                        if matches!(name.as_str(), "ByteView" | "TextView") && args.len() <= 1 =>
                    {
                        let origin = match args.first() {
                            Some(TypeArg::Origin(origin)) => Some(origin),
                            Some(TypeArg::Type(ty)) => {
                                return Err(Diagnostic::new(
                                    ty.span,
                                    "T001",
                                    format!("{name} requires an origin argument"),
                                ));
                            }
                            None => None,
                        };
                        let origin = origins.resolve(origin, syntax.span, position)?;
                        if name == "TextView" {
                            Ty::TextView(origin)
                        } else {
                            Ty::ByteView(origin)
                        }
                    }
                    [name] if name == "List" => Ty::List(Box::new(type_arg(0, origins)?)),
                    [name] if name == "Slice" => Ty::Slice(Box::new(type_arg(0, origins)?)),
                    [name] if name == "Result" => {
                        result(type_arg(0, origins)?, type_arg(1, origins)?)
                    }
                    [name] if args.is_empty() && name == "void" => Ty::Unit,
                    [name] if args.is_empty() && crate::ir::IntegerType::named(name).is_some() => {
                        Ty::Integer(crate::ir::IntegerType::named(name).expect("integer name"))
                    }
                    [name] if args.is_empty() && crate::ir::FloatType::named(name).is_some() => {
                        Ty::Float(crate::ir::FloatType::named(name).expect("float name"))
                    }
                    [name] if args.is_empty() && name == "bool" => Ty::Bool,
                    [name] if args.is_empty() && name == "Bytes" => Ty::Bytes,
                    [name]
                        if args.is_empty()
                            && name == "_TextBacking"
                            && self.inputs[module].standard
                                == Some(crate::stdlib::Module::Text) =>
                    {
                        Ty::TextBacking
                    }
                    [name] if args.is_empty() && name == "never" => Ty::Never,
                    _ => {
                        if args.is_empty()
                            && let [name] = path.as_slice()
                            && let Some(kind) = crate::ir::BuiltinEnum::named(name)
                        {
                            return Ok(Ty::BuiltinEnum(kind));
                        }
                        let owner = match self.symbol(module, path, syntax.span)? {
                            super::Symbol::Record(id) => Owner::Record(id),
                            super::Symbol::Enum(id) => Owner::Enum(id),
                            super::Symbol::Alias(id) => {
                                let template = self.alias_template(program, id, syntax.span)?;
                                let arguments = self.type_arguments(
                                    program,
                                    module,
                                    Owner::Alias(id),
                                    explicit,
                                    origins,
                                    position,
                                    syntax.span,
                                )?;
                                origins
                                    .alias_arguments
                                    .extend(arguments.values.iter().filter_map(|argument| {
                                        match argument {
                                            Argument::Origin(origin @ Origin::Inferred { .. }) => {
                                                Some(*origin)
                                            }
                                            _ => None,
                                        }
                                    }));
                                let mut expansion =
                                    template.instantiate(program, id, arguments, syntax.span)?;
                                expansion.freshen_pointers(program, &self.aliases, syntax.span)?;
                                origins.pointer_wf.extend(expansion.pointer_wf);
                                for (longer, shorter) in expansion.requirements.iter() {
                                    origins.requirements.require(longer, shorter);
                                }
                                for argument in expansion.type_arguments {
                                    super::well_formed::requirements(
                                        program,
                                        &argument,
                                        &mut origins.requirements,
                                    );
                                    if !origins.type_arguments.contains(&argument) {
                                        origins.type_arguments.push(argument);
                                    }
                                }
                                for required in expansion.type_requirements {
                                    origins.require(required);
                                }
                                return Ok(expansion.ty);
                            }
                            symbol @ (super::Symbol::Function(_) | super::Symbol::Trait(_)) => {
                                return Err(Diagnostic::new(
                                    syntax.span,
                                    "T001",
                                    if matches!(symbol, super::Symbol::Trait(_)) {
                                        "a trait is not a value type"
                                    } else {
                                        "a function is not a type"
                                    },
                                ));
                            }
                        };
                        let application = self.type_arguments(
                            program,
                            module,
                            owner,
                            explicit,
                            origins,
                            position,
                            syntax.span,
                        )?;
                        for argument in application.retained.into_iter().chain(
                            application
                                .values
                                .iter()
                                .filter_map(|argument| match argument {
                                    Argument::Type(ty) => Some(ty.clone()),
                                    Argument::Origin(_) => None,
                                }),
                        ) {
                            if !origins.type_arguments.contains(&argument) {
                                origins.type_arguments.push(argument);
                            }
                        }
                        let ty = match owner {
                            Owner::Record(id) => Ty::Record(id, application.values),
                            Owner::Enum(id) => Ty::Enum(id, application.values),
                            _ => unreachable!("resolved nominal declaration"),
                        };
                        for required in program.application_type_requirements(&ty) {
                            origins.require(required);
                        }
                        ty
                    }
                }
            }
        };
        Ok(ty)
    }
}

pub(super) fn supported(program: &crate::ir::CheckedProgram, ty: &Ty, span: Span) -> Result<()> {
    super::function_pointers::validate(program, ty, span, false)?;
    if ty.is_open() {
        return super::aliases::template_supported(program, ty, span, false);
    }
    supported_context(program, ty, span, MemberContext::default())
}

pub(super) fn member_has_exclusive(program: &crate::ir::CheckedProgram, ty: &Ty) -> bool {
    member_shape(program, ty).exclusive
}

pub(super) fn member_cleanup_supported(
    program: &crate::ir::CheckedProgram,
    ty: &Ty,
    span: Span,
) -> Result<()> {
    let shape = member_shape(program, ty);
    if shape.exclusive && shape.open_owned {
        return Err(Diagnostic::new(
            span,
            "T010",
            "exclusive collection member cleanup with unknown owned payloads needs general recovery; not supported yet",
        ));
    }
    Ok(())
}

pub(super) fn member_reference_supported(
    program: &crate::ir::CheckedProgram,
    access: Access,
    referent: &Ty,
    context: MemberContext,
    span: Span,
) -> Result<()> {
    if access == Access::Exclusive {
        let shape = member_shape(program, referent);
        // Whole typed pointee populations can carry closed nested Exclusive
        // contents. Opaque payloads and readonly member shells still lack the
        // necessary storage/cleanup interpretation.
        if context.shared || shape.open_owned {
            return Err(Diagnostic::new(
                span,
                "T010",
                "exclusive borrowed components through collection elements with unknown referent contents or shared shells are not supported yet",
            ));
        }
    }
    Ok(())
}

// Header templates precede installation of their function's Copy/Drop facts.
// Inspect immediate owned structure instead. An unknown owned payload still
// needs general member cleanup when mixed with a concrete Ex frontier.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct MemberShape {
    exclusive: bool,
    open_owned: bool,
}

fn member_shape(program: &crate::ir::CheckedProgram, root: &Ty) -> MemberShape {
    use std::collections::BTreeMap;
    let mut nodes = BTreeMap::new();
    let mut order = vec![];
    let mut pending = vec![root.clone()];
    while let Some(ty) = pending.pop() {
        if nodes.contains_key(&ty) {
            continue;
        }
        let mut shape = MemberShape::default();
        let children = if let Some((_, access)) = ty.borrow() {
            shape.exclusive = access == Access::Exclusive;
            vec![]
        } else if matches!(ty, Ty::Parameter(_)) {
            shape.open_owned = true;
            vec![]
        } else {
            program
                .storage_shape(&ty)
                .components()
                .map(|(_, child)| child)
                .collect::<Vec<_>>()
        };
        pending.extend(children.iter().cloned());
        nodes.insert(ty.clone(), (shape, children));
        order.push(ty);
    }
    let mut shapes = nodes
        .iter()
        .map(|(ty, (shape, _))| (ty.clone(), *shape))
        .collect::<BTreeMap<_, _>>();
    // Monotone structural facts also cover borrow-free owned cycles. References
    // stop the walk; changing recursive parameterized schemas are rejected by
    // nominal classification, before admission. No current-function bounds are
    // queried while a header template is still being installed.
    loop {
        let mut changed = false;
        for ty in order.iter().rev() {
            let (mut shape, ref children) = nodes[ty];
            for child in children {
                let child = shapes[child];
                shape.exclusive |= child.exclusive;
                shape.open_owned |= child.open_owned;
            }
            if shapes[ty] != shape {
                shapes.insert(ty.clone(), shape);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    shapes[root]
}

#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct MemberContext {
    pub element: bool,
    pub borrowed: bool,
    shared: bool,
}

impl MemberContext {
    pub fn element(self) -> Self {
        Self {
            element: true,
            ..self
        }
    }

    pub fn referent(self, access: Access) -> Self {
        Self {
            borrowed: self.borrowed || self.element,
            shared: self.shared || (self.element && access == Access::Shared),
            ..self
        }
    }
}

pub(super) fn supported_context(
    program: &crate::ir::CheckedProgram,
    ty: &Ty,
    span: Span,
    context: MemberContext,
) -> Result<()> {
    super::function_pointers::validate(program, ty, span, false)?;
    fn visit(
        program: &crate::ir::CheckedProgram,
        ty: &Ty,
        span: Span,
        context: MemberContext,
        active: &mut Vec<Ty>,
        checked: &mut std::collections::BTreeSet<(Ty, MemberContext)>,
    ) -> Result<()> {
        if !program.contains_borrow(ty) {
            return Ok(());
        }
        if active.contains(ty) {
            return Err(Diagnostic::new(
                span,
                "T010",
                "recursive referenced data needs finite alias summaries; not supported yet",
            ));
        }
        if checked.contains(&(ty.clone(), context)) {
            return Ok(());
        }
        if let Ty::List(item) = ty
            && !context.borrowed
        {
            member_cleanup_supported(program, item, span)?;
        }
        active.push(ty.clone());
        match ty {
            Ty::Reference {
                access, referent, ..
            } => {
                if context.element {
                    member_reference_supported(program, *access, referent, context, span)?;
                }
                visit(
                    program,
                    referent,
                    span,
                    context.referent(*access),
                    active,
                    checked,
                )?;
            }
            _ => {
                for (component, child) in program.storage_shape(ty).components() {
                    let context = if component == crate::ir::borrowing::Component::Element {
                        context.element()
                    } else {
                        context
                    };
                    visit(program, &child, span, context, active, checked)?;
                }
            }
        }
        active.pop();
        checked.insert((ty.clone(), context));
        Ok(())
    }
    visit(
        program,
        ty,
        span,
        context,
        &mut Vec::new(),
        &mut Default::default(),
    )
}

pub(super) fn embedded_origins(ty: &Ty) -> Vec<Origin> {
    match ty {
        Ty::ByteView(origin) | Ty::TextView(origin) => vec![*origin],
        Ty::Reference {
            origin, referent, ..
        } => {
            let mut origins = vec![*origin];
            origins.extend(embedded_origins(referent));
            origins
        }
        Ty::Record(_, args) | Ty::Enum(_, args) => args
            .iter()
            .flat_map(|argument| match argument {
                Argument::Origin(origin) => vec![*origin],
                Argument::Type(ty) => embedded_origins(ty),
            })
            .collect(),
        Ty::Tuple(items) => items.iter().flat_map(embedded_origins).collect(),
        Ty::List(item) | Ty::Slice(item) => embedded_origins(item),
        Ty::Result(ok, error) => {
            let mut origins = embedded_origins(ok);
            origins.extend(embedded_origins(error));
            origins
        }
        _ => vec![],
    }
}
