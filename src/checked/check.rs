use super::*;
use crate::diag::{DiagClass, Diagnostic, Result};
use crate::hir::{Binding, DeclId, Program};
use crate::pkg::PackageGraph;
use crate::syntax::{ast, lexer::Literal};
use ast::{DeclKind, ExprKind, TypeArgument, TypeKind};
use std::collections::{BTreeMap, BTreeSet};

#[path = "body.rs"]
mod body;

pub fn check_package(hir: &Program, graph: &PackageGraph) -> Result<CheckedProgram> {
    let mut checker = Checker {
        hir,
        checked: CheckedProgram::default(),
        declarations: BTreeMap::new(),
        pending_consts: BTreeMap::new(),
        active_consts: BTreeSet::new(),
        constants: BTreeMap::new(),
        next_expr: 0,
    };
    let mut tests = Vec::new();
    let mut functions = Vec::new();
    let mut impls = Vec::new();
    for (&file, source) in &hir.files {
        for (index, decl) in source.declarations.iter().enumerate() {
            let id = DeclId { file, index };
            let name = decl.name().unwrap_or_default().to_owned();
            let span = decl.span;
            let is_pub = decl.public;
            let entry = match &decl.kind {
                DeclKind::Struct {
                    view,
                    generics,
                    regions,
                    ..
                } => {
                    if !generics.is_empty() || !regions.is_empty() {
                        return Err(unsupported(span, "generic or region-bearing struct"));
                    }
                    let index = StructId(checker.checked.structs.len());
                    checker.checked.structs.push(CheckedStruct {
                        name,
                        is_pub,
                        is_view: *view,
                        is_copy: derives(decl, "Copy"),
                        is_debug: derives(decl, "Debug"),
                        fields: Vec::new(),
                        span,
                    });
                    Declaration::Struct(index)
                }
                DeclKind::Enum { generics, .. } => {
                    if !generics.is_empty() {
                        return Err(unsupported(span, "generic enum"));
                    }
                    let index = EnumId(checker.checked.enums.len());
                    checker.checked.enums.push(CheckedEnum {
                        name,
                        is_pub,
                        is_copy: derives(decl, "Copy"),
                        is_debug: derives(decl, "Debug"),
                        variants: Vec::new(),
                        span,
                    });
                    Declaration::Enum(index)
                }
                DeclKind::Const { .. } => {
                    let index = ConstId(checker.pending_consts.len());
                    checker.pending_consts.insert(id, index);
                    Declaration::Const(index)
                }
                DeclKind::Function(_) => {
                    let index = checker.reserve_function(decl, None);
                    functions.push((index, decl));
                    Declaration::Function(index)
                }
                DeclKind::Impl {
                    generics,
                    target,
                    trait_: None,
                    predicates,
                    members,
                } if generics.is_empty() && predicates.is_empty() => {
                    impls.push((target, members, span));
                    continue;
                }
                DeclKind::Test { .. } => {
                    tests.push(id);
                    continue;
                }
                DeclKind::Import(_) => continue,
                _ => return Err(unsupported(span, "declaration")),
            };
            checker.declarations.insert(id, entry);
        }
    }

    let declarations = checker.declarations.clone();
    for (&id, &entry) in &declarations {
        match (&hir.declaration(id).kind, entry) {
            (DeclKind::Struct { fields, .. }, Declaration::Struct(index)) => {
                checker.checked.structs[index.0].fields = checker.fields(fields)?;
            }
            (DeclKind::Enum { variants, .. }, Declaration::Enum(index)) => {
                let mut names = BTreeSet::new();
                checker.checked.enums[index.0].variants = variants
                    .iter()
                    .map(|variant| {
                        if !names.insert(&variant.name) {
                            return Err(invalid(variant.span, "duplicate enum variant"));
                        }
                        let payload = match &variant.payload {
                            ast::VariantPayload::Unit => VariantPayload::Unit,
                            ast::VariantPayload::Tuple(types) => VariantPayload::Tuple(
                                types
                                    .iter()
                                    .map(|ty| checker.ty(ty))
                                    .collect::<Result<_>>()?,
                            ),
                            ast::VariantPayload::Record(fields) => {
                                let enum_is_pub = checker.checked.enums[index.0].is_pub;
                                let mut checked = checker.fields(fields)?;
                                for field in &mut checked {
                                    field.is_pub = enum_is_pub;
                                }
                                VariantPayload::Record(checked)
                            }
                        };
                        Ok(CheckedVariant {
                            name: variant.name.clone(),
                            payload,
                        })
                    })
                    .collect::<Result<_>>()?;
            }
            _ => {}
        }
    }
    checker.validate_nominals()?;
    for &id in checker.pending_consts.clone().keys() {
        let (ty, value) = checker.constant(id)?;
        let decl = hir.declaration(id);
        checker.checked.consts.push(CheckedConst {
            name: decl.name().unwrap().into(),
            is_pub: decl.public,
            ty,
            value,
            span: decl.span,
        });
    }
    for (target, members, span) in impls {
        let ty = checker.ty(target)?;
        let owner = match ty {
            Type::Struct(id) => checker.checked.structs[id.0].span,
            Type::Enum(id) => checker.checked.enums[id.0].span,
            _ => return Err(invalid(span, "inherent impl requires a nominal type")),
        };
        if checker.module(owner.file) != checker.module(span.file) {
            return Err(invalid(
                span,
                "inherent impl must be in the type's declaring module",
            ));
        }
        for member in members {
            if !matches!(member.kind, DeclKind::Function(_)) {
                return Err(unsupported(member.span, "inherent impl member"));
            }
            if checker.checked.functions.iter().any(|method| {
                method.inherent_on.as_ref() == Some(&ty)
                    && Some(method.name.as_str()) == member.name()
            }) {
                return Err(invalid(member.span, "duplicate inherent method"));
            }
            let index = checker.reserve_function(member, Some(ty.clone()));
            functions.push((index, member));
        }
    }
    for &(index, decl) in &functions {
        checker.header(decl, index)?;
    }
    for (path, module) in &hir.modules {
        let package = &graph.packages[&module.package];
        checker.checked.modules.push(CheckedModule {
            path: path.clone(),
            package_id: package.id.clone(),
            module_id: package.module_identity(path),
            files: module.files.clone(),
            exports: checker.exports(path)?,
        });
        if graph.selected.contains(path)
            && (package.name.is_none() || package.entry.as_ref() == Some(path))
            && let Some(&Declaration::Function(id)) = module
                .declarations
                .get("main")
                .and_then(|id| declarations.get(id))
        {
            let f = &checker.checked.functions[id.0];
            if !f.params.is_empty() || !matches!(f.return_ty, Type::Void | Type::I64) {
                return Err(invalid(
                    f.span,
                    "main must take no parameters and return void or i64, optionally with a fallible header",
                ));
            }
            checker.require_debug(f.result_header_err.as_ref(), f.span)?;
            checker.checked.entry = Some(id);
        }
    }
    for (index, decl) in functions {
        let DeclKind::Function(f) = &decl.kind else {
            unreachable!()
        };
        let signature = &checker.checked.functions[index.0];
        let params = signature.params.clone();
        let from = signature.from_params.clone();
        let ret = signature.return_ty.clone();
        let err = signature.result_header_err.clone();
        let (locals, body) = body::check(
            &mut checker,
            &params,
            &from,
            ret,
            err,
            f.body.as_ref().unwrap(),
        )?;
        checker.checked.functions[index.0].locals = locals;
        checker.checked.functions[index.0].body = body;
    }
    for id in tests {
        let decl = hir.declaration(id);
        let DeclKind::Test { name, result, body } = &decl.kind else {
            unreachable!()
        };
        let (ret, err) = checker.result(result.as_ref())?;
        checker.require_debug(err.as_ref(), decl.span)?;
        let (locals, body) = body::check(&mut checker, &[], &[], ret, err.clone(), body)?;
        let module = &hir.files[&id.file].module;
        checker.checked.tests.push(CheckedTest {
            name: name.clone(),
            id_json: graph.packages[&hir.modules[module].package].test_id(module, name),
            err_ty: err,
            locals,
            body,
            span: decl.span,
        });
    }
    Ok(checker.checked)
}

fn empty_block(span: Span) -> CheckedBlock {
    CheckedBlock {
        span,
        statements: Vec::new(),
        tail: None,
        ty: Type::Void,
        cleanup: Vec::new(),
        exit: None,
    }
}

pub(super) fn invalid(span: Span, message: impl Into<String>) -> Diagnostic {
    Diagnostic::invalid("V1010", message).at(span)
}

fn unsupported(span: Span, feature: &str) -> Diagnostic {
    Diagnostic::new(
        "V0501",
        DiagClass::Unsupported,
        format!("{feature} is outside the Slice 1 checker"),
    )
    .at(span)
}

fn derives(decl: &ast::Decl, marker: &str) -> bool {
    decl.attributes.iter().any(|attr| matches!(attr, ast::Attribute::Derive(markers) if markers.iter().any(|name| name == marker)))
}

struct Checker<'a> {
    hir: &'a Program,
    checked: CheckedProgram,
    declarations: BTreeMap<DeclId, Declaration>,
    pending_consts: BTreeMap<DeclId, ConstId>,
    active_consts: BTreeSet<DeclId>,
    constants: BTreeMap<DeclId, (Type, Constant)>,
    next_expr: usize,
}

impl Checker<'_> {
    fn exports(&self, root: &std::path::Path) -> Result<Vec<(String, Declaration)>> {
        let mut names = BTreeSet::new();
        let mut visited = BTreeSet::new();
        let mut pending = vec![root];
        while let Some(path) = pending.pop() {
            if !visited.insert(path) {
                continue;
            }
            let module = &self.hir.modules[path];
            names.extend(module.exports.keys());
            pending.extend(module.wildcards.iter().filter_map(|binding| match binding {
                Binding::Module(path) => Some(path.as_path()),
                _ => None,
            }));
        }
        let Some(&file) = self.hir.modules[root].files.first() else {
            return Ok(Vec::new());
        };
        let site = Span {
            file,
            start: 0,
            end: 0,
        };
        let mut exports = Vec::new();
        for name in names {
            match self.hir.public_member(root, name, site) {
                Ok(Some(Binding::Declaration(id))) => {
                    exports.push((name.clone(), self.declarations[&id]))
                }
                // Wildcard ambiguity is diagnosed when a source use resolves it.
                Err(error) if error.code != "V0404" => return Err(error),
                _ => {}
            }
        }
        Ok(exports)
    }

    fn module(&self, file: FileId) -> &std::path::Path {
        &self.hir.files[&file].module
    }

    fn lookup<'a>(
        &self,
        span: Span,
        mut path: impl Iterator<Item = &'a str>,
    ) -> Result<Option<Binding>> {
        let Some(first) = path.next() else {
            return Ok(None);
        };
        let mut binding = self.hir.lookup(span.file, first, span)?;
        for name in path {
            binding = match binding {
                Some(Binding::Module(module)) => {
                    match self.hir.public_member(&module, name, span)? {
                        Some(found) => Some(found),
                        None => {
                            return Err(invalid(
                                span,
                                format!("{name} is private or absent in this module"),
                            ));
                        }
                    }
                }
                Some(Binding::Standard(mut prefix)) => {
                    prefix.push(name.into());
                    Some(Binding::Standard(prefix))
                }
                _ => return Ok(None),
            };
        }
        Ok(binding)
    }

    fn ty(&mut self, ty: &ast::Type) -> Result<Type> {
        let span = ty.span;
        Ok(match &ty.kind {
            TypeKind::Void => Type::Void,
            TypeKind::Never => Type::Never,
            TypeKind::Tuple(types) => {
                Type::Tuple(types.iter().map(|ty| self.ty(ty)).collect::<Result<_>>()?)
            }
            TypeKind::Option(elem) => Type::Option(Box::new(self.ty(elem)?)),
            TypeKind::Result(ok, err) => Type::result(self.ty(ok)?, self.ty(err)?),
            TypeKind::Path(segments) => {
                let end = segments.last().unwrap();
                if segments[..segments.len() - 1]
                    .iter()
                    .any(|segment| !segment.arguments.is_empty())
                {
                    return Err(unsupported(span, "generic qualification"));
                }
                let binding =
                    self.lookup(span, segments.iter().map(|segment| segment.name.as_str()))?;
                let name = match &binding {
                    Some(Binding::Standard(path)) => path.last().map(String::as_str),
                    None if segments.len() == 1 => Some(end.name.as_str()),
                    _ => None,
                };
                let args = &end.arguments;
                if let Some(Binding::Declaration(id)) = binding {
                    match (self.declarations[&id], args.is_empty()) {
                        (Declaration::Struct(id), true) => Type::Struct(id),
                        (Declaration::Enum(id), true) => Type::Enum(id),
                        _ => {
                            return Err(invalid(
                                span,
                                format!("{} is not a type of this arity", end.name),
                            ));
                        }
                    }
                } else if let Some(name) = name {
                    if args.is_empty() {
                        return scalar(name)
                            .ok_or_else(|| invalid(span, format!("unknown type {name}")));
                    }
                    let inner = |this: &mut Self, arg: &TypeArgument| match arg {
                        TypeArgument::Type(ty) => this.ty(ty),
                        _ => Err(invalid(span, "expected a type argument")),
                    };
                    match (name, args.as_slice()) {
                        ("Array", [elem, len]) => {
                            let elem = Box::new(inner(self, elem)?);
                            let len = match len {
                                TypeArgument::Constant(expr) => self.length(expr)?,
                                TypeArgument::Type(ast::Type {
                                    kind: TypeKind::Path(parts),
                                    ..
                                }) => {
                                    let Some(Binding::Declaration(id)) =
                                        self.lookup(span, parts.iter().map(|p| p.name.as_str()))?
                                    else {
                                        return Err(invalid(span, "unknown array length constant"));
                                    };
                                    let (_, value) = self.constant(id)?;
                                    as_length(value, span)?
                                }
                                _ => return Err(invalid(span, "expected an integer array length")),
                            };
                            Type::Array { elem, len }
                        }
                        ("Span", [arg]) => Type::Span(Box::new(inner(self, arg)?)),
                        ("MutSpan", [arg]) => Type::MutSpan(Box::new(inner(self, arg)?)),
                        ("Option", [arg]) => Type::Option(Box::new(inner(self, arg)?)),
                        ("Range", [arg]) => Type::Range(Box::new(inner(self, arg)?)),
                        ("Result", [ok, err]) => Type::result(inner(self, ok)?, inner(self, err)?),
                        _ => {
                            return Err(invalid(
                                span,
                                format!("unknown type or invalid arguments for {name}"),
                            ));
                        }
                    }
                } else {
                    return Err(invalid(span, format!("unknown type {}", end.name)));
                }
            }
            _ => return Err(unsupported(span, "type expression")),
        })
    }

    fn fields(&mut self, fields: &[ast::Field]) -> Result<Vec<CheckedField>> {
        let mut names = BTreeSet::new();
        fields
            .iter()
            .map(|field| {
                if !names.insert(&field.name) {
                    return Err(invalid(field.span, "duplicate field"));
                }
                Ok(CheckedField {
                    name: field.name.clone(),
                    is_pub: field.public,
                    ty: self.ty(&field.ty)?,
                    span: field.span,
                })
            })
            .collect()
    }

    fn validate_nominals(&self) -> Result<()> {
        let program = &self.checked;
        for s in &program.structs {
            for field in &s.fields {
                if !s.is_view && field.ty.is_view(program) {
                    return Err(Diagnostic::invalid(
                        "V1006",
                        "an owning struct cannot store a dependent view",
                    )
                    .at(field.span));
                }
                self.markers(&field.ty, s.is_copy, s.is_debug, field.span)?;
            }
        }
        for e in &program.enums {
            for variant in &e.variants {
                for ty in payload_types(&variant.payload) {
                    if ty.is_view(program) {
                        return Err(Diagnostic::invalid(
                            "V1006",
                            "an enum cannot store a dependent view",
                        )
                        .at(e.span));
                    }
                    self.markers(ty, e.is_copy, e.is_debug, e.span)?;
                }
            }
        }
        // Reject recursive by-value layouts with an iterative topological pass.
        let mut edges = BTreeMap::new();
        let mut collect = |owner, span, fields: Vec<&Type>| {
            let mut fields = fields;
            let mut dependencies = BTreeSet::new();
            while let Some(ty) = fields.pop() {
                match ty {
                    Type::Struct(id) => {
                        dependencies.insert(DeclarationKey::Struct(*id));
                    }
                    Type::Enum(id) => {
                        dependencies.insert(DeclarationKey::Enum(*id));
                    }
                    Type::Array { elem, .. } | Type::Option(elem) => fields.push(elem),
                    Type::Tuple(items) => fields.extend(items),
                    Type::Result { ok, err } => fields.extend([ok.as_ref(), err.as_ref()]),
                    _ => {}
                }
            }
            edges.insert(owner, (span, dependencies));
        };
        for (index, s) in program.structs.iter().enumerate() {
            collect(
                DeclarationKey::Struct(StructId(index)),
                s.span,
                s.fields.iter().map(|f| &f.ty).collect(),
            );
        }
        for (index, e) in program.enums.iter().enumerate() {
            collect(
                DeclarationKey::Enum(EnumId(index)),
                e.span,
                e.variants
                    .iter()
                    .flat_map(|v| payload_types(&v.payload))
                    .collect(),
            );
        }
        while !edges.is_empty() {
            let ready: BTreeSet<_> = edges
                .iter()
                .filter_map(|(id, (_, deps))| deps.is_empty().then_some(*id))
                .collect();
            if ready.is_empty() {
                return Err(invalid(
                    edges.values().next().unwrap().0,
                    "recursive by-value data layout",
                ));
            }
            edges.retain(|id, (_, deps)| {
                deps.retain(|dep| !ready.contains(dep));
                !ready.contains(id)
            });
        }
        Ok(())
    }

    fn markers(&self, ty: &Type, copy: bool, debug: bool, span: Span) -> Result<()> {
        if copy && !ty.is_copy(&self.checked) {
            return Err(invalid(span, "deriving Copy requires Copy components"));
        }
        if debug && !ty.is_debug(&self.checked) {
            return Err(invalid(span, "deriving Debug requires Debug components"));
        }
        Ok(())
    }

    fn require_debug(&self, ty: Option<&Type>, span: Span) -> Result<()> {
        if ty.is_some_and(|ty| !ty.is_debug(&self.checked)) {
            return Err(invalid(
                span,
                "a fallible main or test requires a Debug error type",
            ));
        }
        Ok(())
    }

    fn result(&mut self, written: Option<&ast::Type>) -> Result<(Type, Option<Type>)> {
        match written {
            Some(ast::Type {
                kind: TypeKind::Result(ok, err),
                ..
            }) => Ok((self.ty(ok)?, Some(self.ty(err)?))),
            Some(ty) => Ok((self.ty(ty)?, None)),
            None => Ok((Type::Void, None)),
        }
    }

    fn reserve_function(&mut self, decl: &ast::Decl, inherent_on: Option<Type>) -> FnId {
        let id = FnId(self.checked.functions.len());
        self.checked.functions.push(CheckedFunction {
            name: decl.name().unwrap().into(),
            inherent_on,
            is_pub: decl.public,
            params: Vec::new(),
            return_ty: Type::Void,
            result_header_err: None,
            from_params: Vec::new(),
            locals: Vec::new(),
            body: empty_block(decl.span),
            may_suspend: false,
            span: decl.span,
        });
        id
    }

    fn header(&mut self, decl: &ast::Decl, index: FnId) -> Result<()> {
        let receiver = self.checked.functions[index.0].inherent_on.clone();
        let DeclKind::Function(f) = &decl.kind else {
            unreachable!()
        };
        if !matches!(f.flavor, ast::FunctionFlavor::Normal)
            || !f.generics.is_empty()
            || !f.predicates.is_empty()
        {
            return Err(unsupported(
                decl.span,
                "function flavor or generic signature",
            ));
        }
        let (ret, err) = self.result(f.result.as_ref())?;
        let mut names = BTreeMap::new();
        let params = f
            .parameters
            .iter()
            .enumerate()
            .map(|(index, p)| {
                if names.insert(p.name.as_str(), index).is_some() {
                    return Err(invalid(p.span, "duplicate parameter"));
                }
                if p.default.is_some()
                    || p.accesses.len() > 1
                    || p.accesses.iter().any(|a| !a.regions.is_empty())
                {
                    return Err(unsupported(p.span, "parameter defaults or region access"));
                }
                let intent = p
                    .accesses
                    .first()
                    .map_or(ParamIntent::Read, |a| match a.intent {
                        ast::Intent::Read => ParamIntent::Read,
                        ast::Intent::Mut => ParamIntent::Mut,
                        ast::Intent::Take => ParamIntent::Take,
                    });
                let ty = if let Some(ty) = &p.ty {
                    self.ty(ty)?
                } else if p.name == "self" {
                    receiver
                        .clone()
                        .ok_or_else(|| invalid(p.span, "self is only available in methods"))?
                } else {
                    return Err(invalid(p.span, "parameter type required"));
                };
                Ok(CheckedParam {
                    local: LocalId(index),
                    name: p.name.clone(),
                    intent,
                    ty,
                    span: p.span,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let view =
            ret.is_view(&self.checked) || err.as_ref().is_some_and(|ty| ty.is_view(&self.checked));
        let mut from = Vec::new();
        let eligible =
            |p: &CheckedParam| p.intent != ParamIntent::Take || p.ty.is_view(&self.checked);
        for name in &f.from {
            let index = *names
                .get(name.as_str())
                .ok_or_else(|| invalid(decl.span, format!("unknown from parameter {name}")))?;
            if !view || !eligible(&params[index]) || from.contains(&index) {
                return Err(invalid(
                    decl.span,
                    format!("invalid from dependency on {name}"),
                ));
            }
            from.push(index);
        }
        if view
            && from.is_empty()
            && params
                .first()
                .is_some_and(|p| p.name == "self" && eligible(p))
        {
            from.push(0);
        }
        if view && from.is_empty() {
            let mut inputs = params.iter().enumerate().filter(|(_, p)| eligible(p));
            if let Some((index, _)) = inputs.next()
                && inputs.next().is_none()
            {
                from.push(index);
            }
        }
        let checked = &mut self.checked.functions[index.0];
        checked.params = params;
        checked.return_ty = ret;
        checked.result_header_err = err;
        checked.from_params = from;
        Ok(())
    }

    fn constant(&mut self, id: DeclId) -> Result<(Type, Constant)> {
        if let Some(value) = self.constants.get(&id) {
            return Ok(value.clone());
        }
        let decl = self.hir.declaration(id);
        let DeclKind::Const { ty, value, .. } = &decl.kind else {
            return Err(invalid(decl.span, "expected a constant declaration"));
        };
        if !self.active_consts.insert(id) {
            return Err(invalid(decl.span, "cyclic constant definition"));
        }
        if self.active_consts.len() > 128 {
            return Err(Diagnostic::new(
                "V1011",
                DiagClass::ImplementationLimit,
                "constant dependency depth exceeds 128",
            )
            .at(decl.span));
        }
        let ty = ty.as_ref().map(|ty| self.ty(ty)).transpose()?;
        let evaluated = self.eval(value, ty.as_ref())?;
        self.active_consts.remove(&id);
        self.constants.insert(id, evaluated.clone());
        Ok(evaluated)
    }

    fn length(&mut self, expr: &ast::Expr) -> Result<u64> {
        let (_, value) = self.eval(expr, None)?;
        as_length(value, expr.span)
    }

    fn eval(&mut self, expr: &ast::Expr, expected: Option<&Type>) -> Result<(Type, Constant)> {
        let span = expr.span;
        let (ty, value) = match &expr.kind {
            ExprKind::Literal(lit) => literal(lit, expected, false, span)?,
            ExprKind::Group(inner) => return self.eval(inner, expected),
            ExprKind::Name(_) | ExprKind::Field(..) => {
                let Some(Binding::Declaration(id)) =
                    self.lookup(span, path(expr).iter().copied())?
                else {
                    return Err(invalid(span, "unknown constant"));
                };
                self.constant(id)?
            }
            ExprKind::Unary("-", inner) if matches!(inner.kind, ExprKind::Literal(_)) => {
                let ExprKind::Literal(lit) = &inner.kind else {
                    unreachable!()
                };
                literal(lit, expected, true, span)?
            }
            ExprKind::Unary(op, inner) => {
                let (ty, value) = self.eval(inner, expected)?;
                let value = match (*op, value) {
                    ("-", Constant::Integer(n)) => n.checked_neg().map(Constant::Integer),
                    ("-", Constant::Float(n)) => Some(Constant::Float(-n)),
                    ("~", Constant::Integer(n)) => Some(Constant::Integer(bit_not(n, &ty))),
                    ("not", Constant::Bool(b)) => Some(Constant::Bool(!b)),
                    _ => None,
                }
                .ok_or_else(|| invalid(span, "invalid constant unary operation"))?;
                (ty, value)
            }
            ExprKind::Binary(op, left, right) => {
                let op = binary_op(op, span)?;
                let (ty, left) = self.eval(left, expected.filter(|_| !comparison(op)))?;
                if matches!(
                    (op, &left),
                    (BinaryOp::And, Constant::Bool(false)) | (BinaryOp::Or, Constant::Bool(true))
                ) {
                    self.eval(right, Some(&ty))?;
                    return Ok((ty, left));
                }
                let (_, right) = self.eval(right, Some(&ty))?;
                if matches!(op, BinaryOp::Shl | BinaryOp::Shr)
                    && let (Some((min, max)), Constant::Integer(shift)) =
                        (ty.integer_bounds(), &right)
                    && !(0..i128::from((max - min + 1).ilog2())).contains(shift)
                {
                    return Err(invalid(span, "constant shift count is out of range"));
                }
                let value = const_binary(op, &left, &right)
                    .ok_or_else(|| invalid(span, "invalid or overflowing constant operation"))?;
                let value = match value {
                    Constant::Float(n) if ty == Type::F32 => Constant::Float(f64::from(n as f32)),
                    value => value,
                };
                (if comparison(op) { Type::Bool } else { ty }, value)
            }
            ExprKind::Call(callee, args) => {
                let ExprKind::Field(base, name) = &callee.kind else {
                    return Err(unsupported(span, "constant call"));
                };
                let [arg] = args.as_slice() else {
                    return Err(invalid(span, "constant conversion requires one argument"));
                };
                let ExprKind::Name(target) = &base.kind else {
                    return Err(unsupported(span, "constant call"));
                };
                let Some(target_ty) = scalar(target) else {
                    return Err(unsupported(span, "constant call"));
                };
                if name != "from"
                    || arg.name.is_some()
                    || self.lookup(span, [target.as_str()].into_iter())?.is_some()
                {
                    return Err(unsupported(span, "constant call"));
                }
                let (_, value) = self.eval(&arg.value, None)?;
                let Constant::Integer(n) = value else {
                    return Err(invalid(span, "constant conversion requires integer types"));
                };
                check_integer(&target_ty, n, span)?;
                (target_ty, value)
            }
            _ => return Err(unsupported(span, "constant expression")),
        };
        expect(&self.checked, span, &ty, expected)?;
        if let Constant::Integer(value) = value {
            check_integer(&ty, value, span)?;
        }
        Ok((ty, value))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum DeclarationKey {
    Struct(StructId),
    Enum(EnumId),
}

fn payload_types(payload: &VariantPayload) -> Vec<&Type> {
    match payload {
        VariantPayload::Unit => Vec::new(),
        VariantPayload::Tuple(types) => types.iter().collect(),
        VariantPayload::Record(fields) => fields.iter().map(|field| &field.ty).collect(),
    }
}

fn scalar(name: &str) -> Option<Type> {
    Some(match name {
        "bool" => Type::Bool,
        "int" => Type::Int,
        "uint" => Type::UInt,
        "i8" => Type::I8,
        "i16" => Type::I16,
        "i32" => Type::I32,
        "i64" => Type::I64,
        "u8" => Type::U8,
        "u16" => Type::U16,
        "u32" => Type::U32,
        "u64" => Type::U64,
        "f32" => Type::F32,
        "f64" => Type::F64,
        "Str" => Type::Str,
        "NumericError" => Type::NumericError,
        "SliceError" => Type::SliceError,
        _ => return None,
    })
}

fn path(expr: &ast::Expr) -> Vec<&str> {
    match &expr.kind {
        ExprKind::Name(name) => vec![name],
        ExprKind::Field(base, name) => {
            let mut path = path(base);
            if !path.is_empty() {
                path.push(name);
            }
            path
        }
        _ => Vec::new(),
    }
}

fn as_length(value: Constant, span: Span) -> Result<u64> {
    if let Constant::Integer(n) = value
        && (0..=isize::MAX as i128).contains(&n)
    {
        return Ok(n as u64);
    }
    Err(invalid(
        span,
        "array length must be a nonnegative integer constant within int range",
    ))
}

fn expect(
    program: &CheckedProgram,
    span: Span,
    actual: &Type,
    expected: Option<&Type>,
) -> Result<()> {
    if let Some(expected) = expected
        && actual != expected
        && *actual != Type::Never
    {
        return Err(invalid(
            span,
            format!(
                "expected {}, found {}",
                expected.display_name(program),
                actual.display_name(program)
            ),
        ));
    }
    Ok(())
}

fn is_number(ty: &Type) -> bool {
    ty.integer_bounds().is_some() || matches!(ty, Type::F32 | Type::F64)
}

fn check_integer(ty: &Type, n: i128, span: Span) -> Result<()> {
    if ty
        .integer_bounds()
        .is_some_and(|(min, max)| (min..=max).contains(&n))
    {
        Ok(())
    } else {
        Err(invalid(span, "integer value is out of range for its type"))
    }
}

fn literal(
    lit: &Literal,
    expected: Option<&Type>,
    negative: bool,
    span: Span,
) -> Result<(Type, Constant)> {
    let sign = if negative { -1 } else { 1 };
    let suffix_type =
        |name: &str| scalar(name).ok_or_else(|| invalid(span, "unknown numeric suffix"));
    Ok(match lit {
        Literal::Integer {
            digits,
            radix,
            suffix,
        } => {
            let ty = suffix
                .as_deref()
                .map(suffix_type)
                .transpose()?
                .or_else(|| expected.filter(|ty| ty.integer_bounds().is_some()).cloned())
                .unwrap_or(Type::Int);
            let n = i128::from_str_radix(digits, *radix)
                .map_err(|_| invalid(span, "integer literal is out of range"))?
                * sign;
            check_integer(&ty, n, span)?;
            (ty, Constant::Integer(n))
        }
        Literal::Float { digits, suffix } => {
            let ty = suffix
                .as_deref()
                .map(suffix_type)
                .transpose()?
                .or_else(|| {
                    expected
                        .filter(|ty| matches!(ty, Type::F32 | Type::F64))
                        .cloned()
                })
                .unwrap_or(Type::F64);
            let n = digits
                .parse::<f64>()
                .map_err(|_| invalid(span, "invalid float literal"))?
                * sign as f64;
            let n = if ty == Type::F32 {
                f64::from(n as f32)
            } else {
                n
            };
            if !n.is_finite() || !matches!(ty, Type::F32 | Type::F64) {
                return Err(invalid(span, "float literal is out of range for its type"));
            }
            (ty, Constant::Float(n))
        }
        _ if negative => return Err(invalid(span, "expected a numeric operand")),
        Literal::Byte(byte) => (Type::U8, Constant::Integer(i128::from(*byte))),
        Literal::Bool(value) => (Type::Bool, Constant::Bool(*value)),
        Literal::Text(value) => (Type::Str, Constant::Str(value.clone())),
        Literal::Bytes(bytes) => (
            Type::Span(Box::new(Type::U8)),
            Constant::Bytes(bytes.clone()),
        ),
    })
}

fn binary_op(op: &str, span: Span) -> Result<BinaryOp> {
    use BinaryOp::*;
    Ok(match op {
        "+" => Add,
        "-" => Sub,
        "*" => Mul,
        "/" => Div,
        "%" => Rem,
        "<<" => Shl,
        ">>" => Shr,
        "&" => BitAnd,
        "|" => BitOr,
        "^" => BitXor,
        "==" => Eq,
        "!=" => Ne,
        "<" => Lt,
        "<=" => Le,
        ">" => Gt,
        ">=" => Ge,
        "and" => And,
        "or" => Or,
        _ => return Err(unsupported(span, "operator")),
    })
}

fn comparison(op: BinaryOp) -> bool {
    matches!(
        op,
        BinaryOp::Eq | BinaryOp::Ne | BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge
    )
}

fn bit_not(n: i128, ty: &Type) -> i128 {
    let Some((0, max)) = ty.integer_bounds() else {
        return !n;
    };
    max ^ n
}

fn const_binary(op: BinaryOp, left: &Constant, right: &Constant) -> Option<Constant> {
    use BinaryOp::*;
    use Constant::*;
    if let (Integer(a), Integer(b)) = (left, right) {
        return Some(match op {
            Add => Integer(a.checked_add(*b)?),
            Sub => Integer(a.checked_sub(*b)?),
            Mul => Integer(a.checked_mul(*b)?),
            Div => Integer(a.checked_div(*b)?),
            Rem => Integer(a.checked_rem(*b)?),
            Shl => {
                let shift = u32::try_from(*b).ok()?;
                Integer(a.checked_shl(shift).filter(|n| n >> shift == *a)?)
            }
            Shr => Integer(a.checked_shr(u32::try_from(*b).ok()?)?),
            BitAnd => Integer(a & b),
            BitOr => Integer(a | b),
            BitXor => Integer(a ^ b),
            Eq => Bool(a == b),
            Ne => Bool(a != b),
            Lt => Bool(a < b),
            Le => Bool(a <= b),
            Gt => Bool(a > b),
            Ge => Bool(a >= b),
            _ => return None,
        });
    }
    if let (Float(a), Float(b)) = (left, right) {
        return Some(match op {
            Add => Float(a + b),
            Sub => Float(a - b),
            Mul => Float(a * b),
            Div => Float(a / b),
            Eq => Bool(a == b),
            Ne => Bool(a != b),
            Lt => Bool(a < b),
            Le => Bool(a <= b),
            Gt => Bool(a > b),
            Ge => Bool(a >= b),
            _ => return None,
        });
    }
    match (op, left, right) {
        (Eq, a, b) => Some(Bool(a == b)),
        (Ne, a, b) => Some(Bool(a != b)),
        (And, Bool(a), Bool(b)) => Some(Bool(*a && *b)),
        (Or, Bool(a), Bool(b)) => Some(Bool(*a || *b)),
        _ => None,
    }
}
