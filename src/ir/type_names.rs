#[cfg(test)]
mod tests;

use std::collections::BTreeSet;

use super::{
    CheckedProgram, PointerContract, Ty,
    loans::Access,
    origins::{Origin, Owner},
    parameters::{Argument, TypeRequirement},
};

impl CheckedProgram {
    pub(crate) fn type_name(&self, ty: &Ty) -> String {
        TypeNames::new(self, ty, None).ty(ty)
    }

    pub(crate) fn interface_type_name(&self, ty: &Ty, spelling: &dyn TypeSpelling) -> String {
        TypeNames::new(self, ty, Some(spelling)).ty(ty)
    }

    pub(crate) fn interface_callable_name(
        &self,
        ty: &Ty,
        access: Access,
        spelling: &dyn TypeSpelling,
    ) -> String {
        let Ty::FunctionPointer(contract) = ty else {
            unreachable!("checked callable domain");
        };
        TypeNames::new(self, ty, Some(spelling)).pointer(contract, callable_head(access))
    }
}

fn callable_head(access: Access) -> &'static str {
    match access {
        Access::Shared => "fn",
        Access::Exclusive => "mut fn",
    }
}

pub(crate) trait TypeSpelling {
    fn nominal_name(&self, ty: &Ty) -> String;
    fn trait_name(&self, id: usize) -> String;
    fn origin_name(&self, origin: Origin) -> String;
    fn show_requirement(&self, requirement: &TypeRequirement) -> bool;
}

struct TypeNames<'a> {
    program: &'a CheckedProgram,
    spelling: Option<&'a dyn TypeSpelling>,
    reserved: BTreeSet<String>,
    scopes: Vec<OriginScope>,
    next_origin: usize,
}

struct OriginScope {
    labels: Vec<String>,
    pending_owner: Option<Owner>,
}

// Pending templates retain a reflexive identity edge until their contracts
// close. It identifies a temporary namespace, not a logical domain predicate.
fn pending_identity_owner((longer, shorter): (Origin, Origin)) -> Option<Owner> {
    match longer {
        Origin::Parameter {
            owner: owner @ Owner::Invocation(_),
            index: usize::MAX,
        } if longer == shorter => Some(owner),
        _ => None,
    }
}

impl<'a> TypeNames<'a> {
    fn new(program: &'a CheckedProgram, ty: &Ty, spelling: Option<&'a dyn TypeSpelling>) -> Self {
        let mut names = Self {
            program,
            spelling,
            reserved: BTreeSet::new(),
            scopes: vec![],
            next_origin: 0,
        };
        // A fixed origin anywhere in the type (including a nested domain)
        // must not appear to be captured by a synthesized invocation binder.
        let mut pending = vec![ty];
        while let Some(ty) = pending.pop() {
            match ty {
                Ty::ByteView(origin) | Ty::TextView(origin) | Ty::Reference { origin, .. } => {
                    names.reserve(*origin)
                }
                Ty::Record(_, args) | Ty::Enum(_, args) => {
                    for arg in args {
                        if let Argument::Origin(origin) = arg {
                            names.reserve(*origin);
                        }
                    }
                }
                Ty::FunctionPointer(contract) => {
                    for (longer, shorter) in contract.bounds.iter() {
                        names.reserve(longer);
                        names.reserve(shorter);
                    }
                    for required in &contract.type_requirements {
                        if let TypeRequirement::Outlives { origin, .. } = required {
                            names.reserve(*origin);
                        }
                    }
                }
                _ => {}
            }
            pending.extend(ty.terms());
        }
        names
    }

    fn reserve(&mut self, origin: Origin) {
        if !matches!(
            origin,
            Origin::Bound { .. }
                | Origin::Parameter {
                    owner: Owner::Invocation(_),
                    ..
                }
        ) {
            self.reserved.insert(self.origin(origin));
        }
    }

    fn fresh_origin(&mut self) -> String {
        loop {
            let name = format!("call{}", self.next_origin);
            self.next_origin += 1;
            if self.reserved.insert(name.clone()) {
                return name;
            }
        }
    }

    fn origin(&self, origin: Origin) -> String {
        if let Origin::Bound { depth, index } = origin
            && let Some(scope) = self.scopes.len().checked_sub(depth + 1)
        {
            return self.scopes[scope].labels[index].clone();
        }
        if let Origin::Parameter {
            owner: owner @ Owner::Invocation(_),
            index,
        } = origin
        {
            let label = self
                .scopes
                .iter()
                .rev()
                .find(|scope| scope.pending_owner == Some(owner))
                .and_then(|scope| scope.labels.get(index));
            // Only input slots are invocation binders. Later slots are output
            // elision holes whose relationships are not resolved yet. A bare
            // template component can also lack its surrounding display scope.
            return label.cloned().unwrap_or_else(|| "_".into());
        }
        // Standalone components can contain free bound origins. Keep their
        // explicit depth/index notation rather than inventing a local binder.
        match self.spelling {
            Some(spelling) => spelling.origin_name(origin),
            None => self.program.origin_name(origin),
        }
    }

    fn ty(&mut self, ty: &Ty) -> String {
        match ty {
            Ty::Tuple(items) => {
                let contents = items
                    .iter()
                    .map(|item| self.ty(item))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("({contents}{})", if items.len() == 1 { "," } else { "" })
            }
            Ty::Array(item, length) => format!("Array[{}, {length}]", self.ty(item)),
            Ty::Unit => "void".into(),
            Ty::Never => "never".into(),
            Ty::Integer(kind) => kind.name().into(),
            Ty::Float(kind) => kind.name().into(),
            Ty::NumericVariable(_) => "number".into(),
            Ty::TypeVariable(_) => "_".into(),
            Ty::Parameter(parameter) => {
                let names = &self.program.parameters(parameter.owner).types;
                if let Some(name) = names.get(parameter.index) {
                    name.clone()
                } else {
                    let projection = &self
                        .program
                        .traits
                        .body_projection(*parameter)
                        .expect("checked private projection")
                        .slot;
                    format!("{}.{}", names[projection.subject], projection.member)
                }
            }
            Ty::Bool => "bool".into(),
            Ty::Bytes => "Bytes".into(),
            Ty::TextBacking => "_TextBacking".into(),
            Ty::ByteView(origin) => format!("ByteView[origin {}]", self.origin(*origin)),
            Ty::TextView(origin) => format!("TextView[origin {}]", self.origin(*origin)),
            Ty::Reference {
                origin,
                access,
                referent,
            } => format!(
                "{}[{}] {}",
                if *access == Access::Exclusive {
                    "mut"
                } else {
                    "ref"
                },
                self.origin(*origin),
                self.ty(referent)
            ),
            Ty::BuiltinEnum(kind) => kind.name().into(),
            Ty::FunctionPointer(contract) => self.pointer(contract, "fnptr"),
            Ty::List(item) => format!("List[{}]", self.ty(item)),
            Ty::Slice(item) => format!("Slice[{}]", self.ty(item)),
            Ty::Result(ok, error) => {
                format!("Result[{}, {}]", self.ty(ok), self.ty(error))
            }
            Ty::Record(id, args) => self.nominal(ty, &self.program.records[*id].name, args),
            Ty::Enum(id, args) => self.nominal(ty, &self.program.enums[*id].name, args),
        }
    }

    fn pointer(&mut self, contract: &PointerContract, keyword: &str) -> String {
        let labels: Vec<_> = (0..contract.origin_count)
            .map(|_| self.fresh_origin())
            .collect();
        let mut prefix = labels
            .iter()
            .map(|label| format!("origin {label}"))
            .collect::<Vec<_>>()
            .join(", ");
        // Even a binderless pointer introduces a de Bruijn scope.
        self.scopes.push(OriginScope {
            labels,
            pending_owner: contract.bounds.iter().find_map(pending_identity_owner),
        });
        let mut predicates: Vec<_> = contract
            .bounds
            .iter()
            .filter(|relation| pending_identity_owner(*relation).is_none())
            .map(|(longer, shorter)| {
                format!("origin {}: {}", self.origin(longer), self.origin(shorter))
            })
            .collect();
        let spelling = self.spelling;
        predicates.extend(
            contract
                .type_requirements
                .iter()
                .filter(|required| spelling.is_none_or(|s| s.show_requirement(required)))
                .map(|required| match required {
                    TypeRequirement::Copy(ty) => format!("{}: Copy", self.ty(ty)),
                    TypeRequirement::Sized(ty) => format!("{}: Sized", self.ty(ty)),
                    TypeRequirement::Trait { ty, trait_id } => {
                        let name = spelling.map_or_else(
                            || self.program.traits.names[*trait_id].clone(),
                            |spelling| spelling.trait_name(*trait_id),
                        );
                        format!("{}: {name}", self.ty(ty))
                    }
                    TypeRequirement::Callable {
                        ty,
                        contract,
                        access,
                    } => {
                        let Ty::FunctionPointer(contract) = contract.as_ref() else {
                            unreachable!("checked callable domain");
                        };
                        let contract = self.pointer(contract, callable_head(*access));
                        format!("{}: {contract}", self.ty(ty))
                    }
                    TypeRequirement::Outlives { ty, origin } => {
                        format!("{}: origin {}", self.ty(ty), self.origin(*origin))
                    }
                }),
        );
        if !predicates.is_empty() {
            if !prefix.is_empty() {
                prefix.push(' ');
            }
            prefix.push_str("where ");
            prefix.push_str(&predicates.join(", "));
        }
        if !prefix.is_empty() {
            prefix = format!("for[{prefix}] ");
        }
        let params = contract
            .params
            .iter()
            .map(|ty| self.ty(ty))
            .collect::<Vec<_>>()
            .join(", ");
        let result = self.ty(&contract.result);
        self.scopes.pop();
        format!("{prefix}{keyword}({params}) -> {result}")
    }

    fn nominal(&mut self, ty: &Ty, name: &str, args: &[Argument]) -> String {
        match self.spelling {
            Some(spelling) => self.application(&spelling.nominal_name(ty), args),
            None => self.application(name, args),
        }
    }

    fn application(&mut self, name: &str, args: &[Argument]) -> String {
        if args.is_empty() {
            return name.to_owned();
        }
        format!(
            "{name}[{}]",
            args.iter()
                .map(|argument| match argument {
                    Argument::Type(ty) => self.ty(ty),
                    Argument::Origin(origin) => format!("origin {}", self.origin(*origin)),
                })
                .collect::<Vec<_>>()
                .join(", ")
        )
    }
}
