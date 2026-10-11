mod aliases;
mod authority;
mod body;
mod builtin_header;
mod call_header;
mod classify;
mod drop;
mod entry;
mod flow;
mod inference;
mod methods;
mod parameters;
mod type_application;
mod types;
mod typing;
mod value_types;
mod well_formed;
use body::FunctionChecker;
use parameters::Scope;
use types::Position;

use std::collections::{BTreeMap, BTreeSet};

use crate::ast::{self, Mode};
use crate::ir::{
    self, CheckedProgram, Ty,
    origins::{Origin, Owner},
};
use crate::source::{Diagnostic, Result, Span};

pub(crate) struct Input {
    pub name: String,
    pub syntax: ast::Module,
    pub imports: BTreeMap<String, usize>,
    pub standard: Option<crate::stdlib::Module>,
}

#[derive(Clone, Copy)]
enum Symbol {
    Alias(usize),
    Record(usize),
    Enum(usize),
    Function(usize),
}

#[derive(Clone, Copy)]
struct Declaration {
    symbol: Symbol,
    public: bool,
}

struct FunctionDefinition<'a> {
    module: usize,
    syntax: &'a ast::Function,
    implementation: Option<usize>,
}

pub(crate) fn check(inputs: &[Input]) -> Result<CheckedProgram> {
    let mut symbols = vec![BTreeMap::new(); inputs.len()];
    let mut program = CheckedProgram {
        implementations: vec![],
        alias_parameters: vec![],
        records: vec![],
        enums: vec![],
        signatures: vec![],
        functions: vec![],
        entry: None,
    };
    let mut functions = Vec::new();
    let mut record_defs = Vec::new();
    let mut enum_defs = Vec::new();
    let mut alias_defs = Vec::new();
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
                    name,
                    public,
                    must_use,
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
                    name,
                    public,
                    must_use,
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
                        marker: *must_use,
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
            if reserved_name(name)
                || input.imports.contains_key(name)
                || symbols[module]
                    .insert(name.clone(), Declaration { symbol, public })
                    .is_some()
            {
                return Err(Diagnostic::new(
                    span,
                    "N001",
                    format!("duplicate or reserved declaration {name}"),
                ));
            }
        }
    }
    let mut names = Names {
        inputs,
        symbols,
        methods: BTreeMap::new(),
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
        for variant in *variants {
            if !seen.insert(&variant.name) {
                return Err(Diagnostic::new(variant.span, "N001", "duplicate variant"));
            }
            let payload = variant
                .payload
                .as_ref()
                .map(|ty| names.type_in(&program, *module, ty, origins, Position::Declaration))
                .transpose()?;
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
    let implementation_requirements = names.register_methods(&mut program, &mut functions)?;
    // Drop hooks change affinity, including every enclosing aggregate. Freeze
    // final properties before any parameter Passing or body is checked.
    classify::nominals(&mut program, &record_spans, &enum_spans)?;
    // Copy requirements observe final affinity, including late Drop hooks.
    names.check_aliases(&program)?;
    for (id, declaration) in program.records.iter().enumerate() {
        parameters::validate_copy(&program, &declaration.type_requirements, record_spans[id])?;
    }
    for (id, declaration) in program.enums.iter().enumerate() {
        parameters::validate_copy(&program, &declaration.type_requirements, enum_spans[id])?;
    }
    for site in implementation_requirements {
        parameters::validate_copy(&program, &site.requirements, site.span)?;
    }
    for (function_id, definition) in functions.iter().enumerate() {
        let FunctionDefinition {
            module,
            syntax: function,
            implementation,
        } = definition;
        let inherited = implementation.map(|id| &program.implementations[id]);
        let mut origins = Scope::function(
            function_id,
            inherited.map_or(&[], |header| &header.origins),
            &function.origins,
        )?;
        let mut bounds = origins.bounds(&function.bounds)?;
        if let Some(id) = implementation {
            for (longer, shorter) in program.implementations[*id].bounds.iter() {
                let reparent = |origin: Origin| {
                    origin.reparent(Owner::Implementation(*id), Owner::Function(function_id))
                };
                bounds.require(reparent(longer), reparent(shorter));
            }
        }
        let mut params = Vec::new();
        let mut seen = BTreeSet::new();
        for parameter in &function.params {
            if parameter.name == "_" || !seen.insert(&parameter.name) {
                return Err(Diagnostic::new(
                    parameter.span,
                    "N001",
                    "duplicate or unnamed parameter",
                ));
            }
            let ty = names.type_in(
                &program,
                *module,
                &parameter.ty,
                &mut origins,
                Position::Input,
            )?;
            if function.public {
                names.public_type(&program, &ty, parameter.ty.span)?;
                for argument in &origins.type_arguments {
                    names.public_type(&program, argument, parameter.ty.span)?;
                }
            }
            for argument in &origins.type_arguments {
                types::supported(&program, argument, parameter.ty.span)?;
            }
            types::supported(&program, &ty, parameter.ty.span)?;
            well_formed::check_bounds(&origins.requirements, &mut bounds, true, parameter.span)?;
            origins.requirements = ir::origins::Bounds::default();
            well_formed::check(&program, &ty, &mut bounds, true, parameter.span)?;
            params.push(ir::Param {
                name: parameter.name.clone(),
                passing: passing(&program, parameter.mode, &ty),
                mutable: parameter.mutable,
                ty,
            });
        }
        let result = names.type_in(
            &program,
            *module,
            &function.result,
            &mut origins,
            Position::Output,
        )?;
        if function.public {
            names.public_type(&program, &result, function.result.span)?;
            for argument in &origins.type_arguments {
                names.public_type(&program, argument, function.result.span)?;
            }
        }
        for argument in &origins.type_arguments {
            types::supported(&program, argument, function.result.span)?;
        }
        types::supported(&program, &result, function.result.span)?;
        well_formed::check_bounds(
            &origins.requirements,
            &mut bounds,
            false,
            function.result.span,
        )?;
        well_formed::check(&program, &result, &mut bounds, false, function.result.span)?;
        let type_requirements = origins.type_requirements;
        program.signatures.push(ir::Signature {
            implementation: *implementation,
            name: function.name.clone(),
            origins: origins.labels,
            explicit_origins: inherited.map_or(0, |header| header.origins.len())
                ..inherited.map_or(0, |header| header.origins.len()) + function.origins.len(),
            bounds,
            params,
            result,
        });
        // Rendering a failed requirement needs this header's origin labels.
        parameters::validate_copy(&program, &type_requirements, function.span)?;
    }
    names.check_receivers(&program, &functions)?;
    let entry = match names.symbol(
        0,
        &["main".into()],
        functions.first().map_or(
            Span {
                source: 0,
                start: 0,
                end: 0,
            },
            |definition| definition.syntax.span,
        ),
    )? {
        Symbol::Function(id) => id,
        _ => {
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
    };
    program.entry = Some(entry::check(
        &program,
        inputs,
        entry,
        functions[entry].syntax.span,
    )?);
    let mut drafts = Vec::with_capacity(functions.len());
    for (id, definition) in functions.iter().enumerate() {
        let function = definition.syntax;
        let mut checker = FunctionChecker::new(&program, &names, definition.module, id, function)?;
        let body = checker.block(&function.body, Some(&program.signatures[id].result))?;
        drafts.push(checker.finish(body, function.span)?);
    }
    program.functions = authority::publish(drafts)?;
    Ok(program)
}

pub(crate) fn reserved_name(name: &str) -> bool {
    ir::BuiltinEnum::named(name).is_some()
        || ir::IntegerType::named(name).is_some()
        || ir::FloatType::named(name).is_some()
        || matches!(
            name,
            "Copy"
                | "Drop"
                | "Self"
                | "Unit"
                | "Never"
                | "Bool"
                | "Bytes"
                | "ByteView"
                | "TextView"
                | "List"
                | "Result"
                | "Ok"
                | "Err"
                | "bytes"
                | "list"
                | "replace"
                | "swap"
                | "argument"
                | "read_file"
                | "print_view"
                | "print_i64"
        )
}

// Freeze access under the declaration's known Copy facts. Call checking uses
// the signature's result; it does not resolve a new pass kind from the argument.
fn passing(program: &CheckedProgram, mode: Mode, ty: &Ty) -> ir::Passing {
    match mode {
        Mode::Read if program.copyable(ty) => ir::Passing::ReadCopy,
        Mode::Read => ir::Passing::Shared,
        Mode::Mut => ir::Passing::Exclusive,
        Mode::Take => ir::Passing::Take,
    }
}

struct Names<'a> {
    inputs: &'a [Input],
    symbols: Vec<BTreeMap<String, Declaration>>,
    aliases: aliases::Aliases<'a>,
    methods: BTreeMap<methods::Owner, BTreeMap<String, methods::Member>>,
}

impl Names<'_> {
    fn is_public(&self, module: usize, name: &str) -> bool {
        self.symbols[module][name].public
    }

    fn public_type(&self, program: &CheckedProgram, ty: &Ty, span: Span) -> Result<()> {
        let mut pending = vec![ty];
        while let Some(ty) = pending.pop() {
            let nominal = match ty {
                Ty::Record(id, _) => {
                    Some((program.records[*id].module, &program.records[*id].name))
                }
                Ty::Enum(id, _) => Some((program.enums[*id].module, &program.enums[*id].name)),
                Ty::Reference { referent, .. } | Ty::List(referent) => {
                    pending.push(referent);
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
        let declaration = self.symbols[owner].get(name).ok_or_else(|| {
            Diagnostic::new(
                span,
                "N002",
                format!("unknown declaration {}", path.join(".")),
            )
        })?;
        if owner != module && !declaration.public {
            return Err(Diagnostic::new(
                span,
                "N003",
                format!("{} is private", path.join(".")),
            ));
        }
        Ok(declaration.symbol)
    }
}

fn result(ok: Ty, error: Ty) -> Ty {
    Ty::Result(Box::new(ok), Box::new(error))
}
