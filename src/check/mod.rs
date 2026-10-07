mod body;
mod flow;
use body::FunctionChecker;

use std::collections::{BTreeMap, BTreeSet};

use crate::ast::{self, Mode};
use crate::ir::{self, CheckedProgram, Ty};
use crate::source::{Diagnostic, Result, Span};

pub(crate) struct Input {
    pub syntax: ast::Module,
    pub imports: BTreeMap<String, usize>,
}

#[derive(Clone, Copy)]
enum Symbol {
    Record(usize),
    Enum(usize),
    Function(usize),
}

#[derive(Clone, Copy)]
struct Declaration {
    symbol: Symbol,
    public: bool,
}

pub(crate) fn check(inputs: &[Input]) -> Result<CheckedProgram> {
    let mut symbols = vec![BTreeMap::new(); inputs.len()];
    let mut program = CheckedProgram {
        records: vec![],
        enums: vec![],
        signatures: vec![],
        functions: vec![],
        entry: 0,
    };
    let mut functions = Vec::new();
    let mut record_defs = Vec::new();
    let mut enum_defs = Vec::new();
    for (module, input) in inputs.iter().enumerate() {
        for declaration in &input.syntax.declarations {
            let (name, span, symbol, public) = match declaration {
                ast::Decl::Record {
                    name,
                    public,
                    fields,
                    span,
                } => {
                    let id = program.records.len();
                    program.records.push(ir::Record {
                        name: name.clone(),
                        fields: vec![],
                        copyable: false,
                    });
                    record_defs.push((module, fields, *span));
                    (name, *span, Symbol::Record(id), *public)
                }
                ast::Decl::Enum {
                    name,
                    public,
                    variants,
                    span,
                } => {
                    let id = program.enums.len();
                    program.enums.push(ir::Enum {
                        name: name.clone(),
                        variants: vec![],
                        copyable: false,
                    });
                    enum_defs.push((module, variants, *span));
                    (name, *span, Symbol::Enum(id), *public)
                }
                ast::Decl::Function(function) => {
                    let id = functions.len();
                    functions.push((module, function));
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
    let names = Names { inputs, symbols };
    for (id, (module, fields, _)) in record_defs.iter().enumerate() {
        let mut seen = BTreeSet::new();
        for field in *fields {
            if !seen.insert(&field.name) {
                return Err(Diagnostic::new(
                    field.span,
                    "N001",
                    "duplicate record field",
                ));
            }
            let ty = names.ty(*module, &field.ty)?;
            if contains_view(&ty) {
                return Err(Diagnostic::new(
                    field.span,
                    "T010",
                    "borrowed fields are not supported yet",
                ));
            }
            program.records[id].fields.push((field.name.clone(), ty));
        }
    }
    for (id, (module, variants, span)) in enum_defs.iter().enumerate() {
        if variants.is_empty() {
            return Err(Diagnostic::new(
                *span,
                "T001",
                "an enum needs at least one variant",
            ));
        }
        let mut seen = BTreeSet::new();
        for variant in *variants {
            if !seen.insert(&variant.name) {
                return Err(Diagnostic::new(variant.span, "N001", "duplicate variant"));
            }
            let payload = variant
                .payload
                .as_ref()
                .map(|ty| names.ty(*module, ty))
                .transpose()?;
            if payload.as_ref().is_some_and(contains_view) {
                return Err(Diagnostic::new(
                    variant.span,
                    "T010",
                    "borrowed payloads are not supported yet",
                ));
            }
            program.enums[id]
                .variants
                .push((variant.name.clone(), payload));
        }
    }
    // Recursive type graphs are outside the subset, including recursion through
    // List. Classify each nominal declaration once, regardless of shared fields.
    let mut classifications =
        vec![Classification::Unvisited; program.records.len() + program.enums.len()];
    for (id, (_, _, span)) in record_defs.iter().enumerate() {
        program.records[id].copyable =
            classify(&program, &Ty::Record(id), &mut classifications, *span)?;
    }
    for (id, (_, _, span)) in enum_defs.iter().enumerate() {
        program.enums[id].copyable =
            classify(&program, &Ty::Enum(id), &mut classifications, *span)?;
    }
    for (module, function) in &functions {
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
            let ty = names.ty(*module, &parameter.ty)?;
            if parameter.mode == Mode::Mut && ty == Ty::View {
                return Err(Diagnostic::new(
                    parameter.span,
                    "T010",
                    "mutable view descriptors are not supported yet",
                ));
            }
            params.push(ir::Param {
                name: parameter.name.clone(),
                passing: passing(&program, parameter.mode, &ty),
                mutable: parameter.mutable,
                ty,
            });
        }
        let result = names.ty(*module, &function.result)?;
        if contains_view(&result) {
            return Err(Diagnostic::new(
                function.result.span,
                "B003",
                "borrowed returns need an expressible origin contract; they are not supported yet",
            ));
        }
        program.signatures.push(ir::Signature {
            name: function.name.clone(),
            params,
            result,
        });
    }
    let entry = match names.symbol(
        0,
        &["main".into()],
        functions.first().map_or(
            Span {
                source: 0,
                start: 0,
                end: 0,
            },
            |(_, f)| f.span,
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
        || (signature.result != Ty::I64 && signature.result != result(Ty::I64, Ty::IoError))
    {
        return Err(Diagnostic::new(
            functions[entry].1.span,
            "T001",
            "main must take no parameters and return I64 or Result[I64, IoError]",
        ));
    }
    program.entry = entry;
    for (id, (module, function)) in functions.iter().enumerate() {
        let mut checker = FunctionChecker::new(&program, &names, *module, id, function)?;
        let body = checker.block(&function.body, Some(&program.signatures[id].result))?;
        program.functions.push(ir::Function {
            locals: checker.locals,
            loans: checker.loans,
            body,
        });
    }
    Ok(program)
}

pub(crate) fn reserved_name(name: &str) -> bool {
    matches!(
        name,
        "Unit"
            | "Never"
            | "I64"
            | "Bool"
            | "Bytes"
            | "View"
            | "IoError"
            | "List"
            | "Result"
            | "Ok"
            | "Err"
            | "bytes"
            | "list"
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

fn contains_view(ty: &Ty) -> bool {
    match ty {
        Ty::View => true,
        Ty::List(item) => contains_view(item),
        Ty::Result(ok, err) => contains_view(ok) || contains_view(err),
        _ => false,
    }
}

#[derive(Clone, Copy)]
enum Classification {
    Unvisited,
    Visiting,
    Done(bool),
}

fn classify(
    program: &CheckedProgram,
    ty: &Ty,
    states: &mut [Classification],
    span: Span,
) -> Result<bool> {
    let nominal = match ty {
        Ty::Record(id) => Some(*id),
        Ty::Enum(id) => Some(program.records.len() + id),
        _ => None,
    };
    if let Some(id) = nominal {
        match states[id] {
            Classification::Done(copyable) => return Ok(copyable),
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
    let copyable = match ty {
        Ty::Bytes => false,
        Ty::List(item) => {
            classify(program, item, states, span)?;
            false
        }
        Ty::Result(ok, err) => {
            classify(program, ok, states, span)? & classify(program, err, states, span)?
        }
        Ty::Record(id) => {
            let mut copyable = true;
            for (_, field) in &program.records[*id].fields {
                // Every edge must be checked even after an affine field.
                copyable &= classify(program, field, states, span)?;
            }
            copyable
        }
        Ty::Enum(id) => {
            let mut copyable = true;
            for (_, payload) in &program.enums[*id].variants {
                if let Some(ty) = payload {
                    copyable &= classify(program, ty, states, span)?;
                }
            }
            copyable
        }
        _ => true,
    };
    if let Some(id) = nominal {
        states[id] = Classification::Done(copyable);
    }
    Ok(copyable)
}

struct Names<'a> {
    inputs: &'a [Input],
    symbols: Vec<BTreeMap<String, Declaration>>,
}

impl Names<'_> {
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

    fn ty(&self, module: usize, syntax: &ast::TypeExpr) -> Result<Ty> {
        let ty = match syntax.path.as_slice() {
            [name] if name == "List" && syntax.args.len() == 1 => {
                Ty::List(Box::new(self.ty(module, &syntax.args[0])?))
            }
            [name] if name == "Result" && syntax.args.len() == 2 => result(
                self.ty(module, &syntax.args[0])?,
                self.ty(module, &syntax.args[1])?,
            ),
            _ if !syntax.args.is_empty() => {
                return Err(Diagnostic::new(
                    syntax.span,
                    "T010",
                    "only List[T] and Result[T, E] type applications are supported",
                ));
            }
            [name] => match name.as_str() {
                "Unit" => Ty::Unit,
                "Never" => {
                    return Err(Diagnostic::new(
                        syntax.span,
                        "T010",
                        "Never is an internal control-flow type, not a supported source type",
                    ));
                }
                "I64" => Ty::I64,
                "Bool" => Ty::Bool,
                "Bytes" => Ty::Bytes,
                "View" => Ty::View,
                "IoError" => Ty::IoError,
                _ => self.nominal(module, &syntax.path, syntax.span)?,
            },
            _ => self.nominal(module, &syntax.path, syntax.span)?,
        };
        if ty != Ty::View && contains_view(&ty) {
            return Err(Diagnostic::new(
                syntax.span,
                "T010",
                "containers/results of borrowed views are not supported yet",
            ));
        }
        Ok(ty)
    }

    fn nominal(&self, module: usize, path: &[String], span: Span) -> Result<Ty> {
        match self.symbol(module, path, span)? {
            Symbol::Record(id) => Ok(Ty::Record(id)),
            Symbol::Enum(id) => Ok(Ty::Enum(id)),
            Symbol::Function(_) => Err(Diagnostic::new(span, "T001", "a function is not a type")),
        }
    }
}

fn result(ok: Ty, error: Ty) -> Ty {
    Ty::Result(Box::new(ok), Box::new(error))
}
