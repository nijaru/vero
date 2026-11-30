use super::{FunctionDefinition, Input, Names, parameters::Scope, types::Position};
use crate::ast;
use crate::ir::{CheckedProgram, Ty, origins::Owner as OriginOwner};
use crate::source::{Diagnostic, Result, Span};
use crate::stdlib::Module;

pub(super) struct ImplementationScope {
    pub span: Span,
    pub scope: Scope,
    pub implementation: usize,
}

#[derive(Clone, Copy)]
pub(super) struct Member {
    pub function: usize,
    pub module: usize,
    pub public: bool,
    pub receiver: bool,
    destructor: bool,
}

// Primitive types can have defining source libraries without being nominal
// declarations or introducing nominal origin-binder namespaces.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Owner {
    Record(usize),
    Enum(usize),
    Bytes,
    Slice,
    List,
    Result,
}

impl Owner {
    pub(super) fn primitive(path: &[String]) -> Option<Self> {
        match path {
            [name] => Some(match name.as_str() {
                "Bytes" => Self::Bytes,
                "Slice" => Self::Slice,
                "List" => Self::List,
                "Result" => Self::Result,
                _ => return None,
            }),
            _ => None,
        }
    }

    fn standard(self) -> Option<Module> {
        match self {
            Self::Bytes => Some(Module::Alloc),
            Self::Slice | Self::List => Some(Module::Slice),
            Self::Result => Some(Module::Core),
            Self::Record(_) | Self::Enum(_) => None,
        }
    }
}

pub(super) fn owner(ty: &Ty) -> Option<Owner> {
    match ty {
        Ty::Record(id, _) => Some(Owner::Record(*id)),
        Ty::Enum(id, _) => Some(Owner::Enum(*id)),
        Ty::Bytes => Some(Owner::Bytes),
        Ty::Slice(_) => Some(Owner::Slice),
        Ty::List(_) => Some(Owner::List),
        Ty::Result(..) => Some(Owner::Result),
        _ => None,
    }
}

impl<'a> Names<'a> {
    pub(super) fn register_methods(
        &mut self,
        program: &mut CheckedProgram,
        functions: &mut Vec<FunctionDefinition<'a>>,
    ) -> Result<Vec<ImplementationScope>> {
        let mut required = Vec::new();
        for (module, Input { syntax, .. }) in self.inputs.iter().enumerate() {
            for declaration in &syntax.declarations {
                let ast::Decl::Implementation {
                    kind,
                    parameters: binders,
                    bounds: declared_bounds,
                    ty,
                    functions: members,
                    span,
                    ..
                } = declaration
                else {
                    continue;
                };
                let destructor = match kind {
                    ast::ImplementationKind::Inherent => false,
                    ast::ImplementationKind::Drop => true,
                    ast::ImplementationKind::Trait { .. } => continue,
                };
                let ast::TypeExprKind::Named { path, .. } = &ty.kind else {
                    return Err(Diagnostic::new(
                        *span,
                        "T001",
                        "inherent implementation requires a nominal type",
                    ));
                };
                let primitive = Owner::primitive(path)
                    .is_some_and(|owner| owner.standard() == self.inputs[module].standard);
                if !primitive && path.len() == 1 && super::reserved_name(&path[0]) {
                    return Err(Diagnostic::new(
                        *span,
                        "T001",
                        "inherent implementation requires a nominal type",
                    ));
                }
                if !primitive {
                    match self.symbol(module, path, ty.span)? {
                        super::Symbol::Record(_)
                        | super::Symbol::Enum(_)
                        | super::Symbol::Alias(_) => {}
                        super::Symbol::Function(_) | super::Symbol::Trait(_) => {
                            return Err(Diagnostic::new(
                                *span,
                                "T001",
                                "inherent implementation requires a nominal type",
                            ));
                        }
                    }
                }
                let implementation = program.implementations.len();
                let (mut origins, implementation_parameters) =
                    Scope::generic(OriginOwner::Implementation(implementation), binders)?;
                self.generic_bounds(program, module, declared_bounds, &mut origins)?;
                let mut bounds = std::mem::take(&mut origins.requirements);
                let ty = self.type_in(program, module, ty, &mut origins, Position::Declaration)?;
                for argument in &origins.type_arguments {
                    // Alias templates precede nominal closure. Erased terms
                    // still contribute the completed declaration's domain.
                    origins
                        .type_requirements
                        .extend(program.type_requirements(argument));
                    super::types::supported(program, argument, *span)?;
                    super::well_formed::requirements(program, argument, &mut origins.requirements);
                }
                let owner = owner(&ty).ok_or_else(|| {
                    Diagnostic::new(
                        *span,
                        "T001",
                        "inherent implementation requires a nominal type",
                    )
                })?;
                let defining_module = match owner {
                    Owner::Record(id) => program.records[id].module,
                    Owner::Enum(id) => program.enums[id].module,
                    primitive => self
                        .inputs
                        .iter()
                        .position(|input| input.standard == primitive.standard())
                        .expect("prelude primitive defining module"),
                };
                if !self.same_module(defining_module, module) {
                    return Err(Diagnostic::new(
                        *span,
                        "N003",
                        "inherent implementation must be in the type's defining module",
                    ));
                }
                if owner == Owner::Bytes
                    && (destructor
                        || !implementation_parameters.types.is_empty()
                        || !implementation_parameters.origins.is_empty())
                {
                    return Err(Diagnostic::new(
                        *span,
                        "T001",
                        "primitive Bytes implementation has no origin binders or custom Drop",
                    ));
                }
                if matches!(owner, Owner::Slice | Owner::List)
                    && (destructor || !implementation_parameters.origins.is_empty())
                {
                    return Err(Diagnostic::new(
                        *span,
                        "T001",
                        "primitive sequence implementation has no origin binders or custom Drop",
                    ));
                }
                if owner == Owner::Result
                    && (destructor || !implementation_parameters.origins.is_empty())
                {
                    return Err(Diagnostic::new(
                        *span,
                        "T001",
                        "primitive Result implementation has no origin binders or custom Drop",
                    ));
                }
                if destructor {
                    if members.len() != 1 || members[0].name != "drop" {
                        return Err(Diagnostic::new(
                            *span,
                            "T001",
                            "Drop requires exactly one drop function",
                        ));
                    }
                    bounds = super::drop::bounds(
                        program,
                        &ty,
                        implementation,
                        &implementation_parameters,
                        &bounds,
                        &origins,
                        *span,
                    )?;
                    if program.destructor(&ty).is_some() {
                        return Err(Diagnostic::new(
                            *span,
                            "N001",
                            "duplicate Drop implementation",
                        ));
                    }
                    let function = functions.len();
                    match &ty {
                        Ty::Record(id, _) => program.records[*id].destructor = Some(function),
                        Ty::Enum(id, _) => program.enums[*id].destructor = Some(function),
                        _ => unreachable!("nominal Drop target"),
                    }
                }
                super::well_formed::check_bounds(&origins.requirements, &mut bounds, false, *span)?;
                super::well_formed::check(program, &ty, &mut bounds, false, *span)?;
                required.push(ImplementationScope {
                    span: *span,
                    scope: origins,
                    implementation,
                });
                program.implementations.push(crate::ir::Implementation {
                    associated_types: None,
                    parameters: implementation_parameters,
                    type_requirements: vec![],
                    bounds,
                    ty,
                });
                for function in members {
                    let collision = match owner {
                        Owner::Record(id) => program.records[id]
                            .fields
                            .iter()
                            .any(|field| field.name == function.name),
                        Owner::Enum(id) => program.enums[id]
                            .variants
                            .iter()
                            .any(|(name, _)| name == &function.name),
                        Owner::Bytes | Owner::Slice | Owner::List => false,
                        Owner::Result => matches!(function.name.as_str(), "Ok" | "Err"),
                    };
                    let receiver = function
                        .params
                        .first()
                        .is_some_and(|parameter| parameter.name == "self");
                    if function
                        .params
                        .iter()
                        .skip(1)
                        .any(|parameter| parameter.name == "self")
                    {
                        return Err(Diagnostic::new(
                            function.span,
                            "T001",
                            "self must be the first parameter",
                        ));
                    }
                    let member = Member {
                        function: functions.len(),
                        module,
                        public: function.public,
                        receiver,
                        destructor,
                    };
                    // The free exchange intrinsic and the embedded Slice method
                    // are distinct lookup forms. Other reserved names stay reserved.
                    let slice_swap = owner == Owner::Slice && function.name == "swap";
                    if (super::reserved_name(&function.name) && !slice_swap)
                        || (!destructor && function.name == "drop")
                        || collision
                        || self
                            .methods
                            .entry(owner)
                            .or_default()
                            .insert(function.name.clone(), member)
                            .is_some()
                    {
                        return Err(Diagnostic::new(
                            function.span,
                            "N001",
                            "duplicate, reserved, or colliding member name",
                        ));
                    }
                    functions.push(FunctionDefinition {
                        module,
                        syntax: function,
                        implementation: Some(implementation),
                    });
                }
            }
        }
        Ok(required)
    }

    pub(super) fn check_receivers(
        &self,
        program: &CheckedProgram,
        functions: &[FunctionDefinition<'_>],
    ) -> Result<()> {
        for members in self.methods.values() {
            for member in members.values() {
                if !member.receiver {
                    continue;
                }
                let ty = &program.signatures[member.function].params[0].ty;
                let ty = match ty {
                    Ty::Reference { referent, .. } => referent.as_ref(),
                    _ => ty,
                };
                let expected = program
                    .implementation_target(member.function)
                    .expect("registered method implementation");
                if *ty != expected {
                    return Err(Diagnostic::new(
                        functions[member.function].syntax.params[0].span,
                        "T001",
                        "self type must be the implementing nominal or a reference to it",
                    ));
                }
            }
        }
        Ok(())
    }

    pub(super) fn register_shared_callables(&self, program: &mut CheckedProgram) {
        use crate::ir::{loans::Access, traits::Head};
        for (&owner, members) in &self.methods {
            let head = match owner {
                Owner::Record(id) => Head::Record(id),
                Owner::Enum(id) => Head::Enum(id),
                _ => continue,
            };
            let Some(member) = members.get("$closure_call").or_else(|| members.get("call")) else {
                continue;
            };
            let signature = &program.signatures[member.function];
            if member.public
                && member.receiver
                && signature.parameters.types.is_empty()
                && matches!(
                    &signature.params[0].ty,
                    Ty::Reference {
                        access: Access::Shared,
                        ..
                    }
                )
            {
                program
                    .traits
                    .shared_callables
                    .insert(head, member.function);
            }
        }
    }

    pub(super) fn register_environment_call(
        &mut self,
        record: usize,
        function: usize,
        module: usize,
    ) {
        self.methods
            .entry(Owner::Record(record))
            .or_default()
            .insert(
                "$closure_call".into(),
                Member {
                    function,
                    module,
                    public: true,
                    receiver: true,
                    destructor: false,
                },
            );
    }

    pub(super) fn callable_member(&self, mut ty: &Ty) -> Option<Member> {
        while let Ty::Reference { referent, .. } = ty {
            ty = referent;
        }
        if !matches!(ty, Ty::Record(..) | Ty::Enum(..)) {
            return None;
        }
        let members = self.methods.get(&owner(ty)?)?;
        members
            .get("$closure_call")
            .or_else(|| members.get("call"))
            .copied()
            .filter(|member| member.public && member.receiver)
    }

    pub(super) fn member(
        &self,
        owner: Owner,
        name: &str,
        module: usize,
        span: Span,
    ) -> Result<Option<Member>> {
        let Some(member) = self
            .methods
            .get(&owner)
            .and_then(|members| members.get(name))
            .copied()
        else {
            return Ok(None);
        };
        if member.destructor {
            return Err(Diagnostic::new(
                span,
                "T001",
                "Drop cannot be called explicitly",
            ));
        }
        if !self.same_module(module, member.module) && !member.public {
            return Err(Diagnostic::new(
                span,
                "N003",
                format!("member {name} is private"),
            ));
        }
        Ok(Some(member))
    }
}
