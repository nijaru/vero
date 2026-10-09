use super::{
    FunctionDefinition, Input, Names,
    types::{Origins, Position},
};
use crate::ast;
use crate::ir::{CheckedProgram, Ty, origins::Owner};
use crate::source::{Diagnostic, Result, Span};

#[derive(Clone, Copy)]
pub(super) struct Member {
    pub function: usize,
    pub module: usize,
    pub public: bool,
    pub receiver: bool,
}

pub(super) fn owner(ty: &Ty) -> Option<Owner> {
    match ty {
        Ty::Record(id, _) => Some(Owner::Record(*id)),
        Ty::Enum(id, _) => Some(Owner::Enum(*id)),
        _ => None,
    }
}

impl<'a> Names<'a> {
    pub(super) fn register_methods(
        &mut self,
        program: &mut CheckedProgram,
        functions: &mut Vec<FunctionDefinition<'a>>,
    ) -> Result<()> {
        for (module, Input { syntax, .. }) in self.inputs.iter().enumerate() {
            for declaration in &syntax.declarations {
                let ast::Decl::Implementation {
                    origins: binders,
                    bounds: declared_bounds,
                    ty,
                    functions: members,
                    span,
                } = declaration
                else {
                    continue;
                };
                let ast::TypeExprKind::Named { path, .. } = &ty.kind else {
                    return Err(Diagnostic::new(
                        *span,
                        "T001",
                        "inherent implementation requires a nominal type",
                    ));
                };
                if path.len() == 1 && super::reserved_name(&path[0]) {
                    return Err(Diagnostic::new(
                        *span,
                        "T001",
                        "inherent implementation requires a nominal type",
                    ));
                }
                match self.symbol(module, path, ty.span)? {
                    super::Symbol::Record(_) | super::Symbol::Enum(_) | super::Symbol::Alias(_) => {
                    }
                    super::Symbol::Function(_) => {
                        return Err(Diagnostic::new(
                            *span,
                            "T001",
                            "inherent implementation requires a nominal type",
                        ));
                    }
                };
                let implementation = program.implementations.len();
                let mut origins =
                    Origins::declaration(Owner::Implementation(implementation), binders)?;
                let mut bounds = origins.bounds(declared_bounds)?;
                let ty = self.type_in(program, module, ty, &mut origins, Position::Declaration)?;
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
                    _ => unreachable!("nominal owner"),
                };
                if defining_module != module {
                    return Err(Diagnostic::new(
                        *span,
                        "N003",
                        "inherent implementation must be in the type's defining module",
                    ));
                }
                super::well_formed::check_bounds(&origins.requirements, &mut bounds, false, *span)?;
                super::well_formed::check(program, &ty, &mut bounds, false, *span)?;
                program.implementations.push(crate::ir::Implementation {
                    origins: origins.labels,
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
                        _ => unreachable!("nominal owner"),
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
                    };
                    if super::reserved_name(&function.name)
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
        Ok(())
    }

    pub(super) fn check_receivers(
        &self,
        program: &CheckedProgram,
        functions: &[FunctionDefinition<'_>],
    ) -> Result<()> {
        for members in self.methods.values() {
            for member in members.values().filter(|member| member.receiver) {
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
        if module != member.module && !member.public {
            return Err(Diagnostic::new(
                span,
                "N003",
                format!("member {name} is private"),
            ));
        }
        Ok(Some(member))
    }
}
