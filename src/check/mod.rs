mod aliases;
mod authority;
mod body;
mod drop;
mod flow;
mod inference;
mod methods;
mod types;
mod well_formed;
use body::FunctionChecker;
use types::{Origins, Position};

use std::collections::{BTreeMap, BTreeSet};

use crate::ast::{self, Mode};
use crate::ir::{
    self, CheckedProgram, Ty,
    origins::{Origin, Owner},
};
use crate::source::{Diagnostic, Result, Span};

pub(crate) struct Input {
    pub syntax: ast::Module,
    pub imports: BTreeMap<String, usize>,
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
        alias_origins: vec![],
        records: vec![],
        enums: vec![],
        signatures: vec![],
        functions: vec![],
        entry: 0,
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
                    origins,
                    bounds,
                    ty,
                    span,
                } => {
                    let id = alias_defs.len();
                    let scope = Origins::declaration(Owner::Alias(id), origins)?;
                    program.alias_origins.push(scope.labels.clone());
                    alias_defs.push(aliases::Definition {
                        module,
                        name,
                        ty,
                        bounds,
                        origins,
                    });
                    (name, *span, Symbol::Alias(id), *public)
                }
                ast::Decl::Record {
                    name,
                    public,
                    must_use,
                    origins,
                    bounds,
                    fields,
                    span,
                } => {
                    let id = program.records.len();
                    let origin_scope = Origins::declaration(Owner::Record(id), origins)?;
                    let requirements = origin_scope.bounds(bounds)?;
                    program.records.push(ir::Record {
                        module,
                        name: name.clone(),
                        origins: origin_scope.labels.clone(),
                        bounds: requirements,
                        fields: vec![],
                        must_use: *must_use,
                        destructor: None,
                        inhabited: false,
                        copyable: false,
                        needs_drop: false,
                        contains_borrow: false,
                    });
                    record_defs.push((module, fields, *span, origin_scope));
                    (name, *span, Symbol::Record(id), *public)
                }
                ast::Decl::Enum {
                    name,
                    public,
                    must_use,
                    origins,
                    bounds,
                    variants,
                    span,
                } => {
                    let id = program.enums.len();
                    let origin_scope = Origins::declaration(Owner::Enum(id), origins)?;
                    let requirements = origin_scope.bounds(bounds)?;
                    program.enums.push(ir::Enum {
                        module,
                        name: name.clone(),
                        origins: origin_scope.labels.clone(),
                        bounds: requirements,
                        variants: vec![],
                        must_use: *must_use,
                        destructor: None,
                        inhabited: false,
                        copyable: false,
                        needs_drop: false,
                        contains_borrow: false,
                    });
                    enum_defs.push((module, variants, *span, origin_scope));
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
    for (id, (module, fields, _, origins)) in record_defs.iter_mut().enumerate() {
        let mut seen = BTreeSet::new();
        for field in *fields {
            if !seen.insert(&field.name) {
                return Err(Diagnostic::new(
                    field.span,
                    "N001",
                    "duplicate record field",
                ));
            }
            let ty = names.type_in(&program, *module, &field.ty, origins, Position::Declaration)?;
            if names.is_public(*module, &program.records[id].name) && field.public {
                names.public_type(&program, &ty, field.ty.span)?;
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
    }
    for (id, (module, variants, _, origins)) in enum_defs.iter_mut().enumerate() {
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
            }
            program.enums[id]
                .variants
                .push((variant.name.clone(), payload));
        }
        for (longer, shorter) in origins.requirements.iter() {
            program.enums[id].bounds.require(longer, shorter);
        }
    }
    let record_spans = record_defs
        .iter()
        .map(|(_, _, span, _)| *span)
        .collect::<Vec<_>>();
    let enum_spans = enum_defs
        .iter()
        .map(|(_, _, span, _)| *span)
        .collect::<Vec<_>>();
    classify_nominals(&mut program, &record_spans, &enum_spans)?;
    program.resolve_inhabitation();
    well_formed::nominal_bounds(&mut program);
    names.check_aliases(&program)?;
    for (id, (_, _, span, _)) in record_defs.iter().enumerate() {
        let arguments = (0..program.records[id].origins.len())
            .map(|index| Origin::Parameter {
                owner: Owner::Record(id),
                index,
            })
            .collect();
        types::supported(&program, &Ty::Record(id, arguments), *span)?;
    }
    for (id, (_, _, span, _)) in enum_defs.iter().enumerate() {
        let arguments = (0..program.enums[id].origins.len())
            .map(|index| Origin::Parameter {
                owner: Owner::Enum(id),
                index,
            })
            .collect();
        types::supported(&program, &Ty::Enum(id, arguments), *span)?;
    }
    names.register_methods(&mut program, &mut functions)?;
    // Drop hooks change affinity, including every enclosing aggregate. Freeze
    // final properties before any parameter Passing or body is checked.
    classify_nominals(&mut program, &record_spans, &enum_spans)?;
    for (function_id, definition) in functions.iter().enumerate() {
        let FunctionDefinition {
            module,
            syntax: function,
            implementation,
        } = definition;
        let inherited = implementation.map(|id| &program.implementations[id]);
        let mut origins = Origins::function(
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
        }
        types::supported(&program, &result, function.result.span)?;
        well_formed::check_bounds(
            &origins.requirements,
            &mut bounds,
            false,
            function.result.span,
        )?;
        well_formed::check(&program, &result, &mut bounds, false, function.result.span)?;
        program.signatures.push(ir::Signature {
            implementation: *implementation,
            name: function.name.clone(),
            origins: origins.labels,
            bounds,
            params,
            result,
        });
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
    let signature = &program.signatures[entry];
    if !signature.params.is_empty()
        || (signature.result != Ty::Integer(crate::ir::IntegerType::I64)
            && signature.result
                != result(
                    Ty::Integer(crate::ir::IntegerType::I64),
                    Ty::BuiltinEnum(ir::BuiltinEnum::IoError),
                ))
    {
        return Err(Diagnostic::new(
            functions[entry].syntax.span,
            "T001",
            "main must take no parameters and return I64 or Result[I64, IoError]",
        ));
    }
    program.entry = entry;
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
                | "View"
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

fn classify_nominals(
    program: &mut CheckedProgram,
    record_spans: &[Span],
    enum_spans: &[Span],
) -> Result<()> {
    // Recursive type graphs are outside the subset, including recursion through
    // List. Memoize each nominal once per classification phase, regardless of
    // shared fields.
    let mut classifications =
        vec![Classification::Unvisited; program.records.len() + program.enums.len()];
    for (id, span) in record_spans.iter().enumerate() {
        let properties = classify(
            program,
            &Ty::Record(
                id,
                (0..program.records[id].origins.len())
                    .map(|index| Origin::Parameter {
                        owner: Owner::Record(id),
                        index,
                    })
                    .collect(),
            ),
            &mut classifications,
            *span,
        )?;
        program.records[id].copyable = properties.copyable;
        program.records[id].needs_drop = properties.needs_drop;
        program.records[id].contains_borrow = properties.contains_borrow;
        program.records[id].must_use = properties.must_use;
    }
    for (id, span) in enum_spans.iter().enumerate() {
        let properties = classify(
            program,
            &Ty::Enum(
                id,
                (0..program.enums[id].origins.len())
                    .map(|index| Origin::Parameter {
                        owner: Owner::Enum(id),
                        index,
                    })
                    .collect(),
            ),
            &mut classifications,
            *span,
        )?;
        program.enums[id].copyable = properties.copyable;
        program.enums[id].needs_drop = properties.needs_drop;
        program.enums[id].contains_borrow = properties.contains_borrow;
        program.enums[id].must_use = properties.must_use;
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct Properties {
    copyable: bool,
    needs_drop: bool,
    contains_borrow: bool,
    must_use: bool,
}

#[derive(Clone, Copy)]
enum Classification {
    Unvisited,
    Visiting,
    Done(Properties),
}

fn classify(
    program: &CheckedProgram,
    ty: &Ty,
    states: &mut [Classification],
    span: Span,
) -> Result<Properties> {
    let nominal = match ty {
        Ty::Record(id, _) => Some(*id),
        Ty::Enum(id, _) => Some(program.records.len() + id),
        _ => None,
    };
    if let Some(id) = nominal {
        match states[id] {
            Classification::Done(properties) => return Ok(properties),
            Classification::Visiting => {
                return Err(Diagnostic::new(
                    span,
                    "T010",
                    "recursive data types are not supported yet",
                ));
            }
            Classification::Unvisited => states[id] = Classification::Visiting,
        }
    }
    let properties = match ty {
        Ty::Bytes => Properties {
            copyable: false,
            needs_drop: true,
            contains_borrow: false,
            must_use: false,
        },
        Ty::View(_) => Properties {
            copyable: true,
            needs_drop: false,
            contains_borrow: true,
            must_use: false,
        },
        Ty::Reference { access, .. } => Properties {
            copyable: *access == ir::loans::Access::Shared,
            needs_drop: false,
            contains_borrow: true,
            must_use: false,
        },
        Ty::List(item) => {
            let item = classify(program, item, states, span)?;
            Properties {
                copyable: false,
                needs_drop: true,
                contains_borrow: item.contains_borrow,
                must_use: false,
            }
        }
        Ty::Result(ok, error) => {
            let ok = classify(program, ok, states, span)?;
            let error = classify(program, error, states, span)?;
            Properties {
                copyable: ok.copyable && error.copyable,
                needs_drop: ok.needs_drop || error.needs_drop,
                contains_borrow: ok.contains_borrow || error.contains_borrow,
                must_use: true,
            }
        }
        Ty::Record(id, _) => {
            let mut result = Properties {
                copyable: program.records[*id].destructor.is_none(),
                needs_drop: program.records[*id].destructor.is_some(),
                contains_borrow: false,
                must_use: program.records[*id].must_use,
            };
            for field in &program.records[*id].fields {
                let field = classify(program, &field.ty, states, span)?;
                result.copyable &= field.copyable;
                result.needs_drop |= field.needs_drop;
                result.contains_borrow |= field.contains_borrow;
                result.must_use |= field.must_use;
            }
            result
        }
        Ty::Enum(id, _) => {
            let mut result = Properties {
                copyable: program.enums[*id].destructor.is_none(),
                needs_drop: program.enums[*id].destructor.is_some(),
                contains_borrow: false,
                must_use: program.enums[*id].must_use,
            };
            for (_, payload) in &program.enums[*id].variants {
                if let Some(ty) = payload {
                    let payload = classify(program, ty, states, span)?;
                    result.copyable &= payload.copyable;
                    result.needs_drop |= payload.needs_drop;
                    result.contains_borrow |= payload.contains_borrow;
                    result.must_use |= payload.must_use;
                }
            }
            result
        }
        _ => Properties {
            copyable: true,
            needs_drop: false,
            contains_borrow: false,
            must_use: false,
        },
    };
    if let Some(id) = nominal {
        states[id] = Classification::Done(properties);
    }
    Ok(properties)
}

struct Names<'a> {
    inputs: &'a [Input],
    symbols: Vec<BTreeMap<String, Declaration>>,
    aliases: aliases::Aliases<'a>,
    methods: BTreeMap<Owner, BTreeMap<String, methods::Member>>,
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
