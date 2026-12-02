mod aliases;
mod authority;
mod bodies;
mod body;
mod builtin_header;
mod call_header;
mod callable;
mod classify;
mod closures;
mod drop;
mod entry;
mod families;
mod flow;
mod function_pointers;
mod headers;
mod inference;
pub(crate) mod interface;
mod invocation;
mod methods;
mod parameters;
mod traits;
mod type_application;
mod types;
mod typing;
mod validity;
mod value_types;
mod well_formed;
use parameters::Scope;
use types::Position;

use std::collections::{BTreeMap, BTreeSet};

use crate::ast;
use crate::ir::{self, CheckedProgram, Ty, origins::Owner};
use crate::source::{Diagnostic, Result, Span};

pub(crate) struct Input {
    pub name: String,
    pub syntax: ast::Module,
    pub imports: BTreeMap<String, usize>,
    pub member_roots: BTreeMap<String, usize>,
    pub standard: Option<crate::stdlib::Module>,
}

impl Input {
    fn member_module(&self, name: &str) -> Option<usize> {
        self.imports
            .get(name)
            .or_else(|| self.member_roots.get(name))
            .copied()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Symbol {
    Alias(usize),
    Record(usize),
    Enum(usize),
    Function(usize),
    Trait(usize),
}

#[derive(Clone, Copy)]
struct Declaration {
    symbol: Symbol,
    public: bool,
    span: Span,
}

struct FunctionDefinition<'a> {
    module: usize,
    syntax: &'a ast::Function,
    implementation: Option<usize>,
}

pub(crate) fn check(inputs: &[Input]) -> Result<CheckedProgram> {
    let module_owners: Vec<_> = (0..inputs.len()).collect();
    check_modules(inputs, &module_owners).map(|(program, _)| program)
}

// Each input retains its lexical import scope. The owner table maps it to the
// representative input of its declaration namespace and privacy boundary.
pub(crate) fn check_modules(
    inputs: &[Input],
    module_owners: &[usize],
) -> Result<(CheckedProgram, interface::Interface)> {
    let mut symbols = vec![BTreeMap::new(); inputs.len()];
    let mut program = CheckedProgram {
        implementations: vec![],
        alias_parameters: vec![],
        records: vec![],
        enums: vec![],
        signatures: vec![],
        trait_signatures: vec![],
        traits: Default::default(),
        functions: vec![],
        entry: None,
        warnings: vec![],
    };
    let mut functions = Vec::new();
    let mut record_defs = Vec::new();
    let mut enum_defs = Vec::new();
    let mut alias_defs = Vec::new();
    let mut trait_defs = Vec::new();
    for (module, input) in inputs.iter().enumerate() {
        for declaration in &input.syntax.declarations {
            let (name, span, symbol, public) = match declaration {
                ast::Decl::Alias {
                    name,
                    public,
                    parameters,
                    bounds,
                    ty,
                    span,
                } => {
                    let id = alias_defs.len();
                    let (_, header) = Scope::generic(Owner::Alias(id), parameters)?;
                    program.alias_parameters.push(header);
                    alias_defs.push(aliases::Definition {
                        module,
                        name,
                        ty,
                        bounds,
                        parameters,
                    });
                    (name, *span, Symbol::Alias(id), *public)
                }
                ast::Decl::Record {
                    debug: _,
                    name,
                    public,
                    must_use,
                    copy,
                    parameters,
                    bounds,
                    fields,
                    span,
                } => {
                    let id = program.records.len();
                    let (origin_scope, header) = Scope::generic(Owner::Record(id), parameters)?;
                    program.records.push(ir::Record {
                        module,
                        name: name.clone(),
                        parameters: header,
                        bounds: Default::default(),
                        type_requirements: vec![],
                        fields: vec![],
                        marker: *must_use,
                        copy_marker: *copy,
                        must_use: *must_use,
                        destructor: None,
                        inhabited: false,
                        copyable: false,
                        needs_drop: false,
                        has_drop_hook: false,
                        contains_borrow: false,
                    });
                    record_defs.push((module, fields, *span, origin_scope, bounds));
                    (name, *span, Symbol::Record(id), *public)
                }
                ast::Decl::Enum {
                    debug: _,
                    name,
                    public,
                    must_use,
                    copy,
                    parameters,
                    bounds,
                    variants,
                    span,
                } => {
                    let id = program.enums.len();
                    let (origin_scope, header) = Scope::generic(Owner::Enum(id), parameters)?;
                    program.enums.push(ir::Enum {
                        module,
                        name: name.clone(),
                        parameters: header,
                        bounds: Default::default(),
                        type_requirements: vec![],
                        variants: vec![],
                        named_fields: BTreeMap::new(),
                        marker: *must_use,
                        copy_marker: *copy,
                        must_use: *must_use,
                        destructor: None,
                        inhabited: false,
                        copyable: false,
                        needs_drop: false,
                        has_drop_hook: false,
                        contains_borrow: false,
                    });
                    enum_defs.push((module, variants, *span, origin_scope, bounds));
                    (name, *span, Symbol::Enum(id), *public)
                }
                ast::Decl::Implementation { .. } => continue,
                ast::Decl::Trait {
                    name, public, span, ..
                } => {
                    let id = trait_defs.len();
                    trait_defs.push((module, declaration));
                    (name, *span, Symbol::Trait(id), *public)
                }
                ast::Decl::Function(function) => {
                    let id = functions.len();
                    functions.push(FunctionDefinition {
                        module,
                        syntax: function,
                        implementation: None,
                    });
                    (
                        &function.name,
                        function.span,
                        Symbol::Function(id),
                        function.public,
                    )
                }
            };
            if reserved_name(name) {
                return Err(Diagnostic::new(
                    span,
                    "N001",
                    format!("duplicate or reserved declaration {name}"),
                ));
            }
            if let Some(previous) = symbols[module_owners[module]].insert(
                name.clone(),
                Declaration {
                    symbol,
                    public,
                    span,
                },
            ) {
                return Err(Diagnostic::new(
                    span,
                    "N001",
                    format!("duplicate or reserved declaration {name}"),
                )
                .related(previous.span, "previous declaration"));
            }
        }
    }
    resolve_exports(inputs, module_owners, &mut symbols)?;
    let local_members = resolve_local_members(inputs, module_owners, &symbols)?;
    for (file, input) in inputs.iter().enumerate() {
        let namespace = &symbols[module_owners[file]];
        if let Some((alias, declaration)) = input
            .imports
            .keys()
            .find_map(|alias| namespace.get(alias).map(|declaration| (alias, declaration)))
        {
            return Err(Diagnostic::new(
                declaration.span,
                "N001",
                format!("duplicate or reserved declaration {alias}"),
            ));
        }
    }
    let mut names = Names {
        inputs,
        module_owners,
        local_members: &local_members,
        symbols,
        methods: BTreeMap::new(),
        traits: traits::Traits::default(),
        aliases: aliases::Aliases::new(alias_defs),
    };
    names.resolve_aliases(&program)?;
    for (id, (module, _, _, scope, bounds)) in record_defs.iter_mut().enumerate() {
        names.generic_bounds(&program, *module, bounds, scope)?;
        program.records[id].bounds = scope.requirements.clone();
        program.records[id].type_requirements = scope.type_requirements.clone();
    }
    for (id, (module, _, _, scope, bounds)) in enum_defs.iter_mut().enumerate() {
        names.generic_bounds(&program, *module, bounds, scope)?;
        program.enums[id].bounds = scope.requirements.clone();
        program.enums[id].type_requirements = scope.type_requirements.clone();
    }
    for (id, (module, fields, _, origins, _)) in record_defs.iter_mut().enumerate() {
        let mut seen = BTreeSet::new();
        for field in *fields {
            if !seen.insert(&field.name) {
                return Err(Diagnostic::new(
                    field.span,
                    "N001",
                    "duplicate record field",
                ));
            }
            let previous_arguments = std::mem::take(&mut origins.type_arguments);
            let ty = names.type_in(&program, *module, &field.ty, origins, Position::Declaration)?;
            if names.is_public(*module, &program.records[id].name) && field.public {
                names.public_type(&program, &ty, field.ty.span)?;
                for argument in &origins.type_arguments {
                    names.public_type(&program, argument, field.ty.span)?;
                }
            }
            for argument in previous_arguments {
                if !origins.type_arguments.contains(&argument) {
                    origins.type_arguments.push(argument);
                }
            }
            program.records[id].fields.push(ir::Field {
                name: field.name.clone(),
                ty,
                public: field.public,
            });
        }
        for (longer, shorter) in origins.requirements.iter() {
            program.records[id].bounds.require(longer, shorter);
        }
        program.records[id].type_requirements = origins.type_requirements.clone();
    }
    for (id, (module, variants, _, origins, _)) in enum_defs.iter_mut().enumerate() {
        let mut seen = BTreeSet::new();
        for (index, variant) in variants.iter().enumerate() {
            if !seen.insert(&variant.name) {
                return Err(Diagnostic::new(variant.span, "N001", "duplicate variant"));
            }
            let mut resolve =
                |ty| names.type_in(&program, *module, ty, origins, Position::Declaration);
            let payload = match &variant.payload {
                ast::VariantPayload::Unit => None,
                ast::VariantPayload::Positional(ty) => Some(resolve(ty)?),
                ast::VariantPayload::Named(fields) => {
                    let mut labels = BTreeSet::new();
                    let mut items = Vec::with_capacity(fields.len());
                    for field in fields {
                        if !labels.insert(&field.name) {
                            return Err(Diagnostic::new(
                                field.span,
                                "N001",
                                "duplicate variant field",
                            ));
                        }
                        items.push(resolve(&field.ty)?);
                    }
                    program.enums[id].named_fields.insert(
                        index,
                        fields.iter().map(|field| field.name.clone()).collect(),
                    );
                    Some(if items.is_empty() {
                        Ty::Unit
                    } else {
                        Ty::Tuple(items)
                    })
                }
            };
            if names.is_public(*module, &program.enums[id].name)
                && let Some(ty) = &payload
            {
                names.public_type(&program, ty, variant.span)?;
                for argument in &origins.type_arguments {
                    names.public_type(&program, argument, variant.span)?;
                }
            }
            program.enums[id]
                .variants
                .push((variant.name.clone(), payload));
        }
        for (longer, shorter) in origins.requirements.iter() {
            program.enums[id].bounds.require(longer, shorter);
        }
        program.enums[id].type_requirements = origins.type_requirements.clone();
    }
    let record_spans = record_defs
        .iter()
        .map(|(_, _, span, _, _)| *span)
        .collect::<Vec<_>>();
    let enum_spans = enum_defs
        .iter()
        .map(|(_, _, span, _, _)| *span)
        .collect::<Vec<_>>();
    classify::nominals(&mut program, &record_spans, &enum_spans)?;
    program.resolve_inhabitation();
    well_formed::nominal_bounds(&mut program, |owner| match owner {
        Owner::Record(id) => &record_defs[id].3.type_arguments,
        Owner::Enum(id) => &enum_defs[id].3.type_arguments,
        _ => unreachable!("nominal requirements"),
    });
    let implementation_scopes = names.register_methods(&mut program, &mut functions)?;
    // Drop hooks change affinity, including every enclosing aggregate. Freeze
    // final properties before any parameter Passing or body is checked.
    classify::nominals(&mut program, &record_spans, &enum_spans)?;
    // Pointer interfaces observe completed nominal bounds and late Drop hooks.
    // Their private domains must never participate in nominal closure.
    for (id, (_, _, _, scope, _)) in record_defs.iter_mut().enumerate() {
        let replacements = scope.close_pointers(
            &program,
            &program.records[id].bounds,
            &program.records[id].type_requirements,
        )?;
        for field in &mut program.records[id].fields {
            field.ty = invocation::replace(&field.ty, &replacements);
        }
        invocation::replace_requirements(&mut program.records[id].type_requirements, &replacements);
    }
    for (id, (_, _, _, scope, _)) in enum_defs.iter_mut().enumerate() {
        let replacements = scope.close_pointers(
            &program,
            &program.enums[id].bounds,
            &program.enums[id].type_requirements,
        )?;
        for (_, payload) in &mut program.enums[id].variants {
            if let Some(ty) = payload {
                *ty = invocation::replace(ty, &replacements);
            }
        }
        invocation::replace_requirements(&mut program.enums[id].type_requirements, &replacements);
    }
    for (span, scope) in record_defs
        .iter()
        .map(|(_, _, span, scope, _)| (span, scope))
        .chain(enum_defs.iter().map(|(_, _, span, scope, _)| (span, scope)))
    {
        for ty in &scope.type_arguments {
            aliases::template_supported(&program, ty, *span, false)?;
        }
    }
    for (id, (_, _, span, _, _)) in record_defs.iter().enumerate() {
        let arguments = program.records[id]
            .parameters
            .rigid_arguments(Owner::Record(id));
        aliases::template_supported(&program, &Ty::Record(id, arguments), *span, false)?;
    }
    for (id, (_, _, span, _, _)) in enum_defs.iter().enumerate() {
        let arguments = program.enums[id]
            .parameters
            .rigid_arguments(Owner::Enum(id));
        aliases::template_supported(&program, &Ty::Enum(id, arguments), *span, false)?;
    }
    // Copy requirements observe final affinity, including late Drop hooks.
    let alias_headers = names.check_aliases(&program)?;
    for (id, declaration) in program.records.iter().enumerate() {
        parameters::validate_requirements(
            &program,
            &declaration.type_requirements,
            record_spans[id],
        )?;
    }
    for (id, declaration) in program.enums.iter().enumerate() {
        parameters::validate_requirements(
            &program,
            &declaration.type_requirements,
            enum_spans[id],
        )?;
    }
    for mut site in implementation_scopes {
        // Close the whole implementation domain before publishing member facts.
        // Structural outlives contributes both typed facts and origin edges;
        // nested pointer domains remain private to their own closure.
        let expanded = parameters::expand_requirements(&program, &site.scope.type_requirements);
        site.scope.type_requirements.clear();
        for required in expanded {
            site.scope.require(required);
        }
        let header = &mut program.implementations[site.implementation];
        for (longer, shorter) in site.scope.requirements.iter() {
            header.bounds.require(longer, shorter);
        }
        let header = &program.implementations[site.implementation];
        let replacements = invocation::finish(
            &program,
            site.scope.pointer_wf,
            &header.bounds,
            &site.scope.type_requirements,
        )?;
        invocation::replace_requirements(&mut site.scope.type_requirements, &replacements);
        let header = &mut program.implementations[site.implementation];
        header.ty = invocation::replace(&header.ty, &replacements);
        header.type_requirements = site.scope.type_requirements;
        parameters::validate_requirements(
            &program,
            &program.implementations[site.implementation].type_requirements,
            site.span,
        )?;
    }
    traits::declare(&mut program, &mut names, trait_defs)?;
    names.register_trait_impls(&mut program, &mut functions)?;
    headers::check(&mut program, &names, &functions)?;
    names
        .traits
        .check_implementations(&mut program, &functions)?;
    names.check_receivers(&program, &functions)?;
    names.register_bound_relays(&mut program);
    names.register_writable_receivers(&mut program);
    program.entry = match names
        .namespace(0)
        .get("main")
        .map(|declaration| declaration.symbol)
    {
        Some(Symbol::Function(id)) => Some(entry::check(
            &program,
            inputs,
            id,
            functions[id].syntax.span,
        )?),
        Some(_) => {
            return Err(Diagnostic::new(
                Span {
                    source: 0,
                    start: 0,
                    end: 0,
                },
                "N002",
                "main must be a function",
            ));
        }
        None => None,
    };
    let flows = closures::resolve(&mut program, &mut names, &mut functions)?;
    names
        .traits
        .register_body_projections(&mut program, &functions)?;
    names.register_callable_methods(&mut program);
    let (function_drafts, warnings) = bodies::check(&mut program, &names, &functions, flows)?;
    program.functions = function_drafts;
    program.warnings = warnings;
    ir::instances::validate_recursion(&program)?;
    let interface = interface::Interface::new(names, alias_headers, &functions);
    Ok((program, interface))
}

pub(crate) fn reserved_name(name: &str) -> bool {
    ir::BuiltinEnum::named(name).is_some()
        || ir::IntegerType::named(name).is_some()
        || ir::FloatType::named(name).is_some()
        || ir::Builtin::free_function(name).is_some()
        || matches!(
            name,
            "fnptr"
                | "Copy"
                | "Sized"
                | "Drop"
                | "Self"
                | "void"
                | "never"
                | "bool"
                | "Bytes"
                | "ByteView"
                | "TextView"
                | "List"
                | "Slice"
                | "Array"
                | "Result"
                | "Ok"
                | "Err"
        )
}
struct Names<'a> {
    module_owners: &'a [usize],
    local_members: &'a [BTreeMap<String, Declaration>],
    inputs: &'a [Input],
    symbols: Vec<BTreeMap<String, Declaration>>,
    aliases: aliases::Aliases<'a>,
    methods: BTreeMap<methods::Owner, BTreeMap<String, methods::Member>>,
    traits: traits::Traits,
}

impl Names<'_> {
    fn namespace(&self, file: usize) -> &BTreeMap<String, Declaration> {
        &self.symbols[self.module_owners[file]]
    }

    fn local_symbol(&self, file: usize, name: &str) -> Option<Declaration> {
        self.local_members[file]
            .get(name)
            .or_else(|| self.namespace(file).get(name))
            .copied()
    }

    fn same_module(&self, left: usize, right: usize) -> bool {
        self.module_owners[left] == self.module_owners[right]
    }

    fn prelude_symbol(&self, name: &str) -> Option<Symbol> {
        let standard = match name {
            "Option" => crate::stdlib::Module::Option,
            "assert" | "drop" => crate::stdlib::Module::Core,
            _ => return None,
        };
        self.standard_symbol(standard, name)
    }

    fn standard_symbol(&self, standard: crate::stdlib::Module, name: &str) -> Option<Symbol> {
        let module = self
            .inputs
            .iter()
            .position(|input| input.standard == Some(standard))?;
        self.symbols[module]
            .get(name)
            .map(|declaration| declaration.symbol)
    }

    fn prelude_constructor(&self, module: usize, name: &str) -> Option<usize> {
        if self.local_symbol(module, name).is_some()
            || self.inputs[module].imports.contains_key(name)
        {
            return None;
        }
        match name {
            "Some" | "None" => match self.prelude_symbol("Option")? {
                Symbol::Enum(id) => Some(id),
                _ => unreachable!("standard Option declaration is an enum"),
            },
            _ => None,
        }
    }

    fn is_public(&self, module: usize, name: &str) -> bool {
        self.namespace(module)[name].public
    }

    fn public_type(&self, program: &CheckedProgram, ty: &Ty, span: Span) -> Result<()> {
        let mut pending = vec![ty];
        while let Some(ty) = pending.pop() {
            let nominal = match ty {
                Ty::Record(id, _) => {
                    Some((program.records[*id].module, &program.records[*id].name))
                }
                Ty::Enum(id, _) => Some((program.enums[*id].module, &program.enums[*id].name)),
                Ty::Reference { referent, .. } | Ty::List(referent) | Ty::Slice(referent) => {
                    pending.push(referent);
                    None
                }
                Ty::FunctionPointer(contract) => {
                    pending.extend(&contract.params);
                    pending.push(&contract.result);
                    None
                }
                Ty::Tuple(items) => {
                    pending.extend(items);
                    None
                }
                Ty::Result(ok, error) => {
                    pending.extend([ok.as_ref(), error.as_ref()]);
                    None
                }
                _ => None,
            };
            if let Some((module, name)) = nominal
                && !self.is_public(module, name)
            {
                return Err(Diagnostic::new(
                    span,
                    "N003",
                    format!("public contract names private type {name}"),
                ));
            }
        }
        Ok(())
    }

    fn symbol(&self, module: usize, path: &[String], span: Span) -> Result<Symbol> {
        let (owner, name) = match path {
            [name] => (module, name),
            [alias, name] => (
                *self.inputs[module].imports.get(alias).ok_or_else(|| {
                    Diagnostic::new(span, "N002", format!("unknown module {alias}"))
                })?,
                name,
            ),
            _ => {
                return Err(Diagnostic::new(
                    span,
                    "N002",
                    "expected a declaration or module-qualified declaration",
                ));
            }
        };
        if path.len() == 1
            && self.local_symbol(module, name).is_none()
            && !self.inputs[module].imports.contains_key(name)
            && let Some(symbol) = self.prelude_symbol(name)
        {
            return Ok(symbol);
        }
        let declaration = if path.len() == 1 {
            self.local_symbol(module, name)
        } else {
            self.namespace(owner).get(name).copied()
        }
        .ok_or_else(|| {
            Diagnostic::new(
                span,
                "N002",
                format!("unknown declaration {}", path.join(".")),
            )
        })?;
        if !self.same_module(owner, module) && !declaration.public {
            return Err(Diagnostic::new(
                span,
                "N003",
                format!("{} is private", path.join(".")),
            ));
        }
        Ok(declaration.symbol)
    }
}

fn resolve_local_members(
    inputs: &[Input],
    owners: &[usize],
    symbols: &[BTreeMap<String, Declaration>],
) -> Result<Vec<BTreeMap<String, Declaration>>> {
    let mut members = vec![BTreeMap::<String, Declaration>::new(); inputs.len()];
    for (file, input) in inputs.iter().enumerate() {
        for import in &input.syntax.imports {
            let ast::ImportPath::Member {
                module,
                member,
                public: false,
            } = &import.path
            else {
                continue;
            };
            let name = import.alias.as_deref().unwrap_or(member);
            if reserved_name(name) || input.imports.contains_key(name) {
                return Err(Diagnostic::new(
                    import.span,
                    "N001",
                    format!("conflicting or reserved import name {name}"),
                ));
            }
            let owner = input.member_module(module).ok_or_else(|| {
                Diagnostic::new(import.span, "N002", format!("unknown module {module}"))
            })?;
            let declaration = symbols[owners[owner]].get(member).copied().ok_or_else(|| {
                Diagnostic::new(
                    import.span,
                    "N002",
                    format!("unknown declaration {module}.{member}"),
                )
            })?;
            if !declaration.public && owners[file] != owners[owner] {
                return Err(Diagnostic::new(
                    import.span,
                    "N003",
                    format!("{module}.{member} is private"),
                ));
            }
            if let Some(previous) = members[file]
                .get(name)
                .or_else(|| symbols[owners[file]].get(name))
                && previous.symbol != declaration.symbol
            {
                return Err(Diagnostic::new(
                    import.span,
                    "N001",
                    format!("conflicting import {name}"),
                )
                .related(previous.span, "previous declaration or import"));
            }
            members[file].insert(
                name.to_owned(),
                Declaration {
                    span: import.span,
                    ..declaration
                },
            );
        }
    }
    Ok(members)
}

fn resolve_exports(
    inputs: &[Input],
    owners: &[usize],
    symbols: &mut [BTreeMap<String, Declaration>],
) -> Result<()> {
    struct Export<'a> {
        destination: usize,
        name: &'a str,
        source: usize,
        member: &'a str,
        span: Span,
    }
    let mut ready = std::collections::VecDeque::new();
    let mut waiting: BTreeMap<(_, _), Vec<_>> = BTreeMap::new();
    for (file, input) in inputs.iter().enumerate() {
        for import in &input.syntax.imports {
            let ast::ImportPath::Member {
                module,
                member,
                public: true,
            } = &import.path
            else {
                continue;
            };
            let name = import.alias.as_deref().unwrap_or(member);
            if reserved_name(name) || name == "main" {
                return Err(Diagnostic::new(
                    import.span,
                    "N001",
                    format!("reserved export name {name}"),
                ));
            }
            let source = input.member_module(module).ok_or_else(|| {
                Diagnostic::new(import.span, "N002", format!("unknown module {module}"))
            })?;
            let export = Export {
                destination: owners[file],
                name,
                source: owners[source],
                member,
                span: import.span,
            };
            if symbols[export.source].contains_key(export.member) {
                ready.push_back(export);
            } else {
                waiting
                    .entry((export.source, export.member))
                    .or_default()
                    .push(export);
            }
        }
    }
    // Wake edges when their source binding is installed. No declaration is
    // copied into a new nominal owner, and each edge is checked at most once.
    while let Some(export) = ready.pop_front() {
        let declaration = symbols[export.source][export.member];
        if !declaration.public {
            return Err(Diagnostic::new(
                export.span,
                "N003",
                format!("cannot re-export private declaration {}", export.member),
            ));
        }
        match symbols[export.destination].entry(export.name.to_owned()) {
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(Declaration {
                    span: export.span,
                    ..declaration
                });
                if let Some(edges) = waiting.remove(&(export.destination, export.name)) {
                    ready.extend(edges);
                }
            }
            std::collections::btree_map::Entry::Occupied(entry)
                if entry.get().symbol != declaration.symbol =>
            {
                return Err(Diagnostic::new(
                    export.span,
                    "N001",
                    format!("conflicting export {}", export.name),
                )
                .related(entry.get().span, "previous declaration"));
            }
            _ => {}
        }
    }
    if let Some(export) = waiting.into_values().flatten().next() {
        return Err(Diagnostic::new(
            export.span,
            "N002",
            format!(
                "cannot resolve exported member {} (missing declaration or cyclic re-export)",
                export.member
            ),
        ));
    }
    Ok(())
}

fn result(ok: Ty, error: Ty) -> Ty {
    Ty::Result(Box::new(ok), Box::new(error))
}

#[cfg(test)]
mod module_tests {
    use super::*;

    #[test]
    fn sibling_files_share_private_declarations_but_not_import_aliases() {
        let sources = [
            ("fn main() -> i64 { helper() + dep.left() }", Some(2)),
            ("fn helper() -> i64 { dep.right() }", Some(3)),
            ("pub fn left() -> i64 { 1 }", None),
            ("pub fn right() -> i64 { 2 }", None),
        ];
        let mut inputs: Vec<_> = sources
            .into_iter()
            .enumerate()
            .map(|(id, (source, dep))| Input {
                name: format!("file{id}"),
                syntax: crate::parser::parse(source, id).unwrap(),
                imports: dep
                    .into_iter()
                    .map(|target| ("dep".into(), target))
                    .collect(),
                member_roots: BTreeMap::new(),
                standard: None,
            })
            .collect();
        assert!(check_modules(&inputs, &[0, 0, 2, 3]).is_ok());
        inputs[2].imports.insert("app".into(), 0);
        inputs[2].syntax =
            crate::parser::parse("pub fn left() -> i64 { app.helper() }", 2).unwrap();
        let error = check_modules(&inputs, &[0, 0, 2, 3])
            .err()
            .expect("private helper leaked");
        assert_eq!(error.code, "N003");
    }
}
