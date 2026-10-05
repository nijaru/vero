mod body;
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
            let (name, span, symbol) = match declaration {
                ast::Decl::Record {
                    name,
                    public,
                    fields,
                    span,
                } => {
                    let id = program.records.len();
                    program.records.push(ir::Record {
                        name: name.clone(),
                        public: *public,
                        fields: vec![],
                        copyable: false,
                    });
                    record_defs.push((module, fields, *span));
                    (name, *span, Symbol::Record(id))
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
                        public: *public,
                        variants: vec![],
                        copyable: false,
                    });
                    enum_defs.push((module, variants, *span));
                    (name, *span, Symbol::Enum(id))
                }
                ast::Decl::Function(function) => {
                    let id = functions.len();
                    functions.push((module, function));
                    (&function.name, function.span, Symbol::Function(id))
                }
            };
            if prelude(name)
                || input.imports.contains_key(name)
                || symbols[module].insert(name.clone(), symbol).is_some()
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
            let ty = names.ty(&program, *module, &field.ty)?;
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
                .map(|ty| names.ty(&program, *module, ty))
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
    // Reject recursive layouts rather than relying on the backend or guessing
    // which indirection would make an incomplete declaration meaningful.
    for (id, (_, _, span)) in record_defs.iter().enumerate() {
        program.records[id].copyable = classify(&program, &Ty::Record(id), &mut Vec::new(), *span)?;
    }
    for (id, (_, _, span)) in enum_defs.iter().enumerate() {
        program.enums[id].copyable = classify(&program, &Ty::Enum(id), &mut Vec::new(), *span)?;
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
            let ty = names.ty(&program, *module, &parameter.ty)?;
            if parameter.mode == Mode::Mut && ty == Ty::View {
                return Err(Diagnostic::new(
                    parameter.span,
                    "T010",
                    "mutable view descriptors are not supported yet",
                ));
            }
            params.push((parameter.name.clone(), parameter.mode, ty));
        }
        let result = names.ty(&program, *module, &function.result)?;
        if contains_view(&result) {
            return Err(Diagnostic::new(
                function.result.span,
                "B003",
                "borrowed returns need an expressible origin contract; they are not supported yet",
            ));
        }
        program.signatures.push(ir::Signature {
            name: function.name.clone(),
            public: function.public,
            params,
            result,
        });
    }
    let entry = match names.symbol(
        &program,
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
        let mut checker = FunctionChecker::new(&program, &names, *module, id);
        let body = checker.block(&function.body, Some(&program.signatures[id].result))?;
        program.functions.push(ir::Function {
            locals: checker.locals,
            body,
        });
    }
    Ok(program)
}

fn prelude(name: &str) -> bool {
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

fn contains_view(ty: &Ty) -> bool {
    match ty {
        Ty::View => true,
        Ty::List(item) => contains_view(item),
        Ty::Result(ok, err) => contains_view(ok) || contains_view(err),
        _ => false,
    }
}

fn classify(program: &CheckedProgram, ty: &Ty, visiting: &mut Vec<Ty>, span: Span) -> Result<bool> {
    if visiting.contains(ty) {
        return Err(Diagnostic::new(
            span,
            "T010",
            "recursive data types are not supported yet",
        ));
    }
    visiting.push(ty.clone());
    let answer = match ty {
        Ty::Bytes => false,
        Ty::List(item) => {
            classify(program, item, visiting, span)?;
            false
        }
        Ty::Result(ok, err) => {
            classify(program, ok, visiting, span)? & classify(program, err, visiting, span)?
        }
        Ty::Record(id) => {
            let mut copyable = true;
            for (_, field) in &program.records[*id].fields {
                copyable &= classify(program, field, visiting, span)?;
            }
            copyable
        }
        Ty::Enum(id) => {
            let mut copyable = true;
            for (_, payload) in &program.enums[*id].variants {
                if let Some(ty) = payload {
                    copyable &= classify(program, ty, visiting, span)?;
                }
            }
            copyable
        }
        _ => true,
    };
    visiting.pop();
    Ok(answer)
}

struct Names<'a> {
    inputs: &'a [Input],
    symbols: Vec<BTreeMap<String, Symbol>>,
}

impl Names<'_> {
    fn symbol(
        &self,
        program: &CheckedProgram,
        module: usize,
        path: &[String],
        span: Span,
    ) -> Result<Symbol> {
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
        let symbol = *self.symbols[owner].get(name).ok_or_else(|| {
            Diagnostic::new(
                span,
                "N002",
                format!("unknown declaration {}", path.join(".")),
            )
        })?;
        let public = match symbol {
            Symbol::Record(id) => program.records[id].public,
            Symbol::Enum(id) => program.enums[id].public,
            Symbol::Function(id) => program.signatures.get(id).is_some_and(|f| f.public),
        };
        if owner != module && !public {
            return Err(Diagnostic::new(
                span,
                "N003",
                format!("{} is private", path.join(".")),
            ));
        }
        Ok(symbol)
    }

    fn ty(&self, program: &CheckedProgram, module: usize, syntax: &ast::TypeExpr) -> Result<Ty> {
        let ty = match syntax.path.as_slice() {
            [name] if name == "List" && syntax.args.len() == 1 => {
                Ty::List(Box::new(self.ty(program, module, &syntax.args[0])?))
            }
            [name] if name == "Result" && syntax.args.len() == 2 => result(
                self.ty(program, module, &syntax.args[0])?,
                self.ty(program, module, &syntax.args[1])?,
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
                "I64" => Ty::I64,
                "Bool" => Ty::Bool,
                "Bytes" => Ty::Bytes,
                "View" => Ty::View,
                "IoError" => Ty::IoError,
                _ => self.nominal(program, module, &syntax.path, syntax.span)?,
            },
            _ => self.nominal(program, module, &syntax.path, syntax.span)?,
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

    fn nominal(
        &self,
        program: &CheckedProgram,
        module: usize,
        path: &[String],
        span: Span,
    ) -> Result<Ty> {
        match self.symbol(program, module, path, span)? {
            Symbol::Record(id) => Ok(Ty::Record(id)),
            Symbol::Enum(id) => Ok(Ty::Enum(id)),
            Symbol::Function(_) => Err(Diagnostic::new(span, "T001", "a function is not a type")),
        }
    }
}

fn result(ok: Ty, error: Ty) -> Ty {
    Ty::Result(Box::new(ok), Box::new(error))
}
