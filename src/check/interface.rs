//! The declaration index retained from checking, and its checked-interface query.
//! File scopes name types; the target module namespace selects declarations.
mod site;
mod view;

use super::{Declaration, FunctionDefinition, Names, Symbol, methods, traits};
use crate::ir::{
    CheckedProgram, FloatType, Param, ParameterDefault, ScalarDefault, Signature, Ty, TypeSpelling,
    origins::{Bounds, Origin, Owner},
    parameters::{Parameter, Parameters, TypeRequirement},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
};
use view::{
    AssociatedBound, Binder, Callable, DeclarationView, Details, Header, NamedType, Properties,
    VariantPayload, View,
};

pub(super) struct AliasHeader {
    pub file: usize,
    pub target: Ty,
    pub bounds: Bounds,
    pub requirements: Vec<TypeRequirement>,
}

struct Scope {
    module: usize,
    name: String,
    imports: BTreeMap<String, usize>,
    members: BTreeMap<String, Declaration>,
}

pub(crate) struct Interface {
    scopes: Vec<Scope>,
    namespaces: Vec<BTreeMap<String, Declaration>>,
    methods: BTreeMap<methods::Owner, BTreeMap<String, methods::Member>>,
    function_files: Vec<usize>,
    aliases: Vec<AliasHeader>,
    traits: Vec<traits::Trait>,
}

impl Interface {
    pub(super) fn new(
        names: Names<'_>,
        aliases: Vec<AliasHeader>,
        functions: &[FunctionDefinition<'_>],
    ) -> Self {
        let scopes = names
            .inputs
            .iter()
            .enumerate()
            .map(|(file, input)| {
                let mut imports = input.imports.clone();
                imports.remove(crate::ast::ITERATION_MODULE);
                imports.remove(crate::ast::DERIVE_DEBUG_MODULE);
                Scope {
                    module: names.module_owners[file],
                    name: input.name.clone(),
                    imports,
                    members: names.local_members[file].clone(),
                }
            })
            .collect();
        Self {
            scopes,
            namespaces: names.symbols,
            methods: names.methods,
            function_files: functions
                .iter()
                .map(|definition| definition.module)
                .collect(),
            aliases,
            traits: names.traits.into_declarations(),
        }
    }

    fn namespace(&self, file: usize) -> &BTreeMap<String, Declaration> {
        &self.namespaces[self.scopes[file].module]
    }

    fn local_symbol(&self, file: usize, name: &str) -> Option<Symbol> {
        self.scopes[file]
            .members
            .get(name)
            .or_else(|| self.namespace(file).get(name))
            .map(|decl| decl.symbol)
    }

    pub(crate) fn inspect_site(
        &self,
        program: &CheckedProgram,
        sources: &[crate::source::Source],
        file: usize,
        (line, column): (usize, usize),
        json: bool,
    ) -> Result<String, String> {
        if self.scopes[file].module != self.scopes[0].module {
            return Err("checked expression inspection is limited to the target module".into());
        }
        site::inspect(program, &sources[file], file, line, column, json)
    }

    pub(crate) fn inspect(
        &self,
        program: &CheckedProgram,
        selector: Option<&str>,
        json: bool,
    ) -> Result<String, String> {
        // The loader checks the target as input zero, which represents its
        // full module even when SOURCE named one particular file in it.
        let target = self.scopes[0].module;
        let query = Query {
            interface: self,
            program,
            target,
            local_details: selector.is_some(),
        };
        let namespace = self.namespace(target);
        let declarations = if let Some(selector) = selector {
            let (name, member) = selector
                .split_once('.')
                .map_or((selector, None), |(ty, member)| (ty, Some(member)));
            let declaration = namespace.get(name).and_then(|declaration| match member {
                None => Some(query.declaration(name, *declaration)),
                Some(member) => query.member(name, declaration.symbol, member),
            });
            vec![declaration.ok_or_else(|| {
                format!("no declaration {selector:?} in the checked target interface")
            })?]
        } else {
            namespace
                .iter()
                .filter(|(_, declaration)| declaration.public)
                .map(|(name, declaration)| query.declaration(name, *declaration))
                .collect()
        };
        View {
            module: &self.scopes[target].name,
            declarations,
        }
        .render(json)
    }
}

struct Query<'a> {
    interface: &'a Interface,
    program: &'a CheckedProgram,
    target: usize,
    local_details: bool,
}

impl Query<'_> {
    fn show_private(&self, file: usize) -> bool {
        self.local_details && self.interface.scopes[file].module == self.target
    }

    fn declaration(&self, name: &str, declaration: Declaration) -> DeclarationView {
        let public = declaration.public;
        let details = match declaration.symbol {
            Symbol::Function(id) => return self.function(name.into(), id, public),
            Symbol::Alias(id) => {
                let alias = &self.interface.aliases[id];
                let parameters = self.program.parameters(Owner::Alias(id));
                let context = self.context(alias.file, Owner::Alias(id));
                Details::Alias {
                    header: context.header(parameters, None, &alias.bounds, &alias.requirements),
                    target: context.ty(&alias.target),
                }
            }
            Symbol::Record(id) => {
                let record = &self.program.records[id];
                let owner = Owner::Record(id);
                let context = self.context(record.module, owner);
                let ty = Ty::Record(id, record.parameters.rigid_arguments(owner));
                Details::Record {
                    header: context.header(
                        &record.parameters,
                        None,
                        &record.bounds,
                        &record.type_requirements,
                    ),
                    properties: self.properties(&ty, record.copy_marker),
                    fields: record
                        .fields
                        .iter()
                        .filter(|field| field.public || self.show_private(record.module))
                        .map(|field| NamedType {
                            name: field.name.clone(),
                            ty: context.ty(&field.ty),
                            modifier: field.public.then_some("pub"),
                            default: None,
                        })
                        .collect(),
                    members: self.members(name, methods::Owner::Record(id), record.destructor),
                }
            }
            Symbol::Enum(id) => {
                let enumeration = &self.program.enums[id];
                let owner = Owner::Enum(id);
                let context = self.context(enumeration.module, owner);
                let ty = Ty::Enum(id, enumeration.parameters.rigid_arguments(owner));
                Details::Enum {
                    header: context.header(
                        &enumeration.parameters,
                        None,
                        &enumeration.bounds,
                        &enumeration.type_requirements,
                    ),
                    properties: self.properties(&ty, enumeration.copy_marker),
                    variants: enumeration
                        .variants
                        .iter()
                        .enumerate()
                        .map(|(variant, (name, ty))| {
                            let payload = ty.as_ref().map(|ty| {
                                if let Some(labels) = enumeration.named_fields.get(&variant) {
                                    VariantPayload::Named {
                                        fields: labels
                                            .iter()
                                            .enumerate()
                                            .map(|(index, name)| NamedType {
                                                name: name.clone(),
                                                ty: context.ty(&self.program.field_type(ty, index)),
                                                modifier: None,
                                                default: None,
                                            })
                                            .collect(),
                                    }
                                } else {
                                    VariantPayload::Positional(context.ty(ty))
                                }
                            });
                            (name.clone(), payload)
                        })
                        .collect(),
                    members: self.members(name, methods::Owner::Enum(id), enumeration.destructor),
                }
            }
            Symbol::Trait(id) => {
                let definition = &self.interface.traits[id];
                Details::Trait {
                    associated_types: definition.associated.clone(),
                    associated_bounds: definition
                        .associated_bounds
                        .iter()
                        .map(|(&member, bound)| {
                            let required = &self.interface.traits[bound.trait_id];
                            let trait_name = self.symbol_name(
                                definition.module,
                                required.module,
                                &self.program.traits.names[bound.trait_id],
                                Symbol::Trait(bound.trait_id),
                                |_| true,
                            );
                            AssociatedBound {
                                member: definition.associated[member].clone(),
                                trait_name,
                                equalities: bound
                                    .equalities
                                    .iter()
                                    .map(|(&left, &right)| {
                                        (
                                            required.associated[left].clone(),
                                            format!("Self.{}", definition.associated[right]),
                                        )
                                    })
                                    .collect(),
                            }
                        })
                        .collect(),
                    members: definition
                        .methods
                        .iter()
                        .map(|(member, &id)| self.trait_method(name, member, id, definition))
                        .collect(),
                }
            }
        };
        DeclarationView {
            name: name.into(),
            public,
            details,
        }
    }

    fn properties(&self, ty: &Ty, copy_marker: bool) -> Properties {
        Properties {
            copy: if self.program.copyable(ty) {
                "guaranteed"
            } else if copy_marker {
                "conditional"
            } else {
                "not_copy"
            },
            provably_uninhabited: !self.program.inhabited(ty),
            custom_drop: self.program.destructor(ty).is_some(),
            must_use: self.program.must_use(ty),
        }
    }

    fn members(
        &self,
        name: &str,
        owner: methods::Owner,
        destructor: Option<usize>,
    ) -> Vec<DeclarationView> {
        self.interface
            .methods
            .get(&owner)
            .into_iter()
            .flatten()
            .filter(|(_, member)| {
                Some(member.function) != destructor && self.visible_member(member)
            })
            .map(|(method, member)| {
                self.function(format!("{name}.{method}"), member.function, member.public)
            })
            .collect()
    }

    fn visible_member(&self, member: &methods::Member) -> bool {
        member.public || self.show_private(member.module)
    }

    fn member(&self, name: &str, symbol: Symbol, member: &str) -> Option<DeclarationView> {
        let (owner, destructor) = match symbol {
            Symbol::Record(id) => (
                methods::Owner::Record(id),
                self.program.records[id].destructor,
            ),
            Symbol::Enum(id) => (methods::Owner::Enum(id), self.program.enums[id].destructor),
            Symbol::Alias(id) => {
                let ty = &self.interface.aliases[id].target;
                // Describe the original declaration, not an instance specialized
                // by an alias. Only nominal owners have member queries here.
                if !matches!(ty, Ty::Record(..) | Ty::Enum(..)) {
                    return None;
                }
                (methods::owner(ty)?, self.program.destructor(ty))
            }
            Symbol::Trait(id) => {
                let definition = &self.interface.traits[id];
                let id = *definition.methods.get(member)?;
                return Some(self.trait_method(name, member, id, definition));
            }
            Symbol::Function(_) => return None,
        };
        let method = self.interface.methods.get(&owner)?.get(member)?;
        (Some(method.function) != destructor && self.visible_member(method))
            .then(|| self.function(format!("{name}.{member}"), method.function, method.public))
    }

    fn function(&self, name: String, id: usize, public: bool) -> DeclarationView {
        let signature = &self.program.signatures[id];
        let context = self.context(self.interface.function_files[id], Owner::Function(id));
        let inherited = signature
            .implementation
            .map(|id| &self.program.implementations[id].parameters);
        let implementation = self
            .program
            .implementation_target(id)
            .map(|ty| context.ty(&ty));
        DeclarationView {
            name,
            public,
            details: Details::Function {
                contract: context.callable(signature, inherited),
                implementation,
            },
        }
    }

    fn trait_method(
        &self,
        name: &str,
        member: &str,
        id: usize,
        definition: &traits::Trait,
    ) -> DeclarationView {
        let signature = &self.program.trait_signatures[id];
        let context = self.context(definition.module, Owner::TraitMethod(id));
        DeclarationView {
            name: format!("{name}.{member}"),
            public: definition.public,
            details: Details::TraitMethod {
                contract: context.callable(signature, None),
            },
        }
    }

    fn context(&self, file: usize, owner: Owner) -> Context<'_> {
        let parameters = self.program.parameters(owner);
        let mut used: BTreeSet<_> = parameters
            .origins
            .iter()
            .filter(|name| !name.is_empty())
            .cloned()
            .collect();
        let mut fresh = (0..).map(|index| format!("input{index}"));
        let origins = parameters
            .origins
            .iter()
            .map(|name| {
                if name.is_empty() {
                    fresh
                        .find(|name| used.insert(name.clone()))
                        .expect("unbounded display labels")
                } else {
                    name.clone()
                }
            })
            .collect();
        Context {
            query: self,
            file,
            owner,
            origins,
        }
    }
}

struct Context<'a> {
    query: &'a Query<'a>,
    file: usize,
    owner: Owner,
    origins: Vec<String>,
}

impl Context<'_> {
    fn ty(&self, ty: &Ty) -> String {
        self.query.program.interface_type_name(ty, self)
    }

    fn nominal(&self, ty: &Ty) -> (usize, &str, Symbol) {
        match ty {
            Ty::Record(id, _) => {
                let record = &self.query.program.records[*id];
                (record.module, &record.name, Symbol::Record(*id))
            }
            Ty::Enum(id, _) => {
                let enumeration = &self.query.program.enums[*id];
                (enumeration.module, &enumeration.name, Symbol::Enum(*id))
            }
            _ => unreachable!("nominal spelling only applies to checked nominal types"),
        }
    }

    fn visible_type(&self, file: usize, name: &str) -> bool {
        self.query.show_private(file) || self.query.interface.namespace(file)[name].public
    }

    fn header(
        &self,
        parameters: &Parameters,
        inherited: Option<&Parameters>,
        bounds: &Bounds,
        requirements: &[TypeRequirement],
    ) -> Header {
        let binder = |parameter: &Parameter, role| match *parameter {
            Parameter::Type(index) => Binder {
                kind: "type",
                name: parameters.types[index].clone(),
                role,
            },
            Parameter::Origin(index) => Binder {
                kind: "origin",
                name: self.origins[index].clone(),
                role,
            },
        };
        let binders = inherited
            .into_iter()
            .flat_map(|p| &p.order)
            .map(|p| binder(p, "implementation"))
            .chain(parameters.order.iter().map(|p| binder(p, "explicit")))
            .chain(
                parameters
                    .origins
                    .iter()
                    .enumerate()
                    .filter(|(_, name)| name.is_empty())
                    .map(|(index, _)| binder(&Parameter::Origin(index), "implicit")),
            )
            .collect();
        let mut predicates: Vec<_> = bounds
            .iter()
            .filter(|(longer, shorter)| longer != shorter)
            .map(|(longer, shorter)| {
                format!(
                    "origin {}: {}",
                    self.origin_name(longer),
                    self.origin_name(shorter)
                )
            })
            .collect();
        predicates.extend(
            requirements
                .iter()
                .filter(|required| self.show_requirement(required))
                .map(|required| match required {
                    TypeRequirement::Copy(ty) => format!("{}: Copy", self.ty(ty)),
                    TypeRequirement::Sized(ty) => format!("{}: Sized", self.ty(ty)),
                    TypeRequirement::Trait { ty, trait_id } => {
                        format!("{}: {}", self.ty(ty), self.trait_name(*trait_id))
                    }
                    TypeRequirement::Callable {
                        ty,
                        contract,
                        access,
                    } => {
                        let contract = self
                            .query
                            .program
                            .interface_callable_name(contract, *access, self);
                        format!("{}: {contract}", self.ty(ty))
                    }
                    TypeRequirement::Outlives { ty, origin } => {
                        format!("{}: origin {}", self.ty(ty), self.origin_name(*origin))
                    }
                }),
        );
        predicates.sort();
        predicates.dedup();
        Header {
            binders,
            bounds: predicates,
        }
    }

    fn default_value(param: &Param) -> Option<String> {
        let default = match param.default.as_ref()? {
            ParameterDefault::Scalar(value) => *value,
            ParameterDefault::View(bytes) => {
                let mut literal = if matches!(param.ty, Ty::ByteView(_)) {
                    String::from("b\"")
                } else {
                    String::from("\"")
                };
                for &byte in bytes {
                    match byte {
                        b'\n' => literal.push_str("\\n"),
                        b'\r' => literal.push_str("\\r"),
                        b'\t' => literal.push_str("\\t"),
                        b'\0' => literal.push_str("\\0"),
                        b'\\' => literal.push_str("\\\\"),
                        b'"' => literal.push_str("\\\""),
                        b' '..=b'~' => literal.push(char::from(byte)),
                        _ => write!(literal, "\\x{byte:02x}").expect("write to String"),
                    }
                }
                literal.push('"');
                return Some(literal);
            }
        };
        Some(match (default, &param.ty) {
            (ScalarDefault::Bool(value), Ty::Bool) => value.to_string(),
            (ScalarDefault::Int(bits), Ty::Integer(kind)) => {
                if kind.signed() {
                    let shift = 64 - kind.width();
                    (((bits << shift) as i64) >> shift).to_string()
                } else {
                    bits.to_string()
                }
            }
            (ScalarDefault::Float(bits), Ty::Float(FloatType::F32)) => {
                format!("{:?}", f32::from_bits(bits as u32))
            }
            (ScalarDefault::Float(bits), Ty::Float(FloatType::F64)) => {
                format!("{:?}", f64::from_bits(bits))
            }
            _ => unreachable!("checked default type"),
        })
    }

    fn callable(&self, signature: &Signature, inherited: Option<&Parameters>) -> Callable {
        Callable {
            header: self.header(
                &signature.parameters,
                inherited,
                &signature.bounds,
                &signature.type_requirements,
            ),
            parameters: signature
                .params
                .iter()
                .map(|param| NamedType {
                    name: param.name.clone(),
                    ty: self.ty(&param.ty),
                    modifier: param.mutable.then_some("var"),
                    default: Self::default_value(param),
                })
                .collect(),
            result: self.ty(&signature.result),
        }
    }
}

impl Query<'_> {
    fn symbol_name(
        &self,
        from: usize,
        file: usize,
        name: &str,
        symbol: Symbol,
        unshadowed: impl Fn(&str) -> bool,
    ) -> String {
        let interface = self.interface;
        let scope = &interface.scopes[from];
        let canonical = || {
            format!(
                "{}::{name}",
                interface.scopes[interface.scopes[file].module].name
            )
        };
        if scope.module != self.target {
            // A re-export's original lexical imports aren't bound in the
            // target. Prefer its target binding or the canonical identity.
            return interface
                .namespace(self.target)
                .iter()
                .find(|(name, decl)| decl.symbol == symbol && decl.public && unshadowed(name))
                .map_or_else(canonical, |(name, _)| name.clone());
        }
        let local = |name: &str| {
            unshadowed(name)
                && interface.local_symbol(from, name) == Some(symbol)
                && interface.scopes.iter().enumerate().all(|(file, sibling)| {
                    sibling.module != scope.module
                        || interface
                            .local_symbol(file, name)
                            .is_none_or(|other| other == symbol)
                })
        };
        if local(name) {
            return name.into();
        }
        if let Some(alias) = scope
            .members
            .keys()
            .chain(interface.namespace(from).keys())
            .find(|name| local(name))
        {
            return alias.clone();
        }
        for (alias, &module) in &scope.imports {
            let consistent = |name: &str| {
                interface
                    .scopes
                    .iter()
                    .filter(|s| s.module == scope.module)
                    .all(|s| {
                        s.imports
                            .get(alias)
                            .and_then(|&module| interface.namespace(module).get(name))
                            .is_none_or(|decl| decl.symbol == symbol)
                    })
            };
            let namespace = interface.namespace(module);
            if let Some((name, _)) = namespace
                .iter()
                .find(|(name, decl)| decl.public && decl.symbol == symbol && consistent(name))
            {
                return format!("{alias}.{name}");
            }
        }
        // Alias expansion can retain types not directly named in this file.
        // Use their module identity rather than an ambiguous bare name.
        canonical()
    }
}

impl Context<'_> {
    fn symbol_name(&self, file: usize, name: &str, symbol: Symbol) -> String {
        let binders = &self.query.program.parameters(self.owner).types;
        self.query
            .symbol_name(self.file, file, name, symbol, |name| {
                !binders.iter().any(|label| label == name)
            })
    }
}

impl TypeSpelling for Context<'_> {
    fn nominal_name(&self, ty: &Ty) -> String {
        let (file, name, symbol) = self.nominal(ty);
        if !self.visible_type(file, name) {
            return "<private type>".into();
        }
        self.symbol_name(file, name, symbol)
    }

    fn trait_name(&self, id: usize) -> String {
        let definition = &self.query.interface.traits[id];
        let name = &self.query.program.traits.names[id];
        self.symbol_name(definition.module, name, Symbol::Trait(id))
    }

    fn origin_name(&self, origin: Origin) -> String {
        match origin {
            Origin::Static => "static".into(),
            Origin::Parameter { owner, index } if owner == self.owner => {
                self.origins[index].clone()
            }
            _ => unreachable!("checked interface origin outside its declaration or pointer scope"),
        }
    }

    fn show_requirement(&self, requirement: &TypeRequirement) -> bool {
        let mut pending = requirement.terms().collect::<Vec<_>>();
        while let Some(ty) = pending.pop() {
            if matches!(ty, Ty::Record(..) | Ty::Enum(..)) {
                let (file, name, _) = self.nominal(ty);
                if !self.visible_type(file, name) {
                    return false;
                }
            }
            pending.extend(ty.terms());
        }
        true
    }
}
