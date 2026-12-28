//! Resolve the low-level type vocabulary and validate C interfaces before lowering.

use super::*;

pub(super) const POINTERS: [(&str, Declaration); 2] = [
    ("Ptr", Declaration::RawPtr(false)),
    ("MutPtr", Declaration::RawPtr(true)),
];

pub(super) fn declarations() -> impl Iterator<Item = (&'static str, Declaration)> {
    use CInteger::*;
    POINTERS
        .into_iter()
        .chain([("CVoid", Declaration::CVoid)])
        .chain(
            [
                ("CChar", Char),
                ("CInt", Int),
                ("CUInt", UInt),
                ("CLong", Long),
                ("CULong", ULong),
                ("CSize", Size),
            ]
            .into_iter()
            .map(|(name, kind)| (name, Declaration::CInteger(kind))),
        )
}

impl CInteger {
    pub(super) fn ty(self) -> Type {
        match self {
            // Both supported x86-64 ABIs and Darwin arm64 use signed char;
            // the hosted Linux AArch64 C ABI uses unsigned char.
            Self::Char if cfg!(all(target_os = "linux", target_arch = "aarch64")) => Type::U8,
            Self::Char => Type::I8,
            Self::Int => Type::I32,
            Self::UInt => Type::U32,
            Self::Long => Type::I64,
            Self::ULong => Type::U64,
            Self::Size => Type::UInt,
        }
    }
}

impl Checker<'_> {
    pub(super) fn raw_pointee(&mut self, ty: &ast::Type, env: &mut TypeEnv) -> Result<Type> {
        if let TypeKind::Path(path) = &ty.kind
            && path.iter().all(|p| p.arguments.is_empty())
            && !(path.len() == 1 && env.generics.params.iter().any(|p| p.name == path[0].name))
            && matches!(self.lookup(ty.span, path.iter().map(|p| p.name.as_str()))?, Some(Binding::Standard(p)) if matches!(self.resolve_standard(&p), Some(Declaration::CVoid)))
        {
            return Ok(Type::CVoid);
        }
        let result = self.ty_in(ty, env)?;
        if matches!(result, Type::Void | Type::Never) {
            return Err(invalid(
                ty.span,
                "raw pointer requires a sized pointee or CVoid",
            ));
        }
        Ok(result)
    }

    pub(super) fn ffi_type(
        &mut self,
        decl: Declaration,
        args: &[TypeArgument],
        env: &mut TypeEnv,
        span: Span,
    ) -> Result<Type> {
        match decl {
            Declaration::CVoid => Err(invalid(
                span,
                "CVoid is only permitted as a raw pointer pointee",
            )),
            Declaration::CInteger(alias) if args.is_empty() => Ok(alias.ty()),
            Declaration::CInteger(_) => Err(invalid(
                span,
                "C integer aliases do not take type arguments",
            )),
            Declaration::RawPtr(mutable) | Declaration::RawSpan(mutable) => {
                let [TypeArgument::Type(arg) | TypeArgument::PathArg(arg)] = args else {
                    return Err(invalid(
                        span,
                        "raw pointer or span requires one element type",
                    ));
                };
                Ok(match decl {
                    Declaration::RawPtr(_) => {
                        Type::RawPtr(mutable, Box::new(self.raw_pointee(arg, env)?))
                    }
                    Declaration::RawSpan(_) if mutable => {
                        Type::MutSpan(Box::new(self.ty_in(arg, env)?))
                    }
                    Declaration::RawSpan(_) => Type::Span(Box::new(self.ty_in(arg, env)?)),
                    _ => unreachable!(),
                })
            }
            _ => unreachable!(),
        }
    }
}

pub(super) fn boundary(decl: &ast::Decl) -> FunctionBoundary {
    let DeclKind::Function(f) = &decl.kind else {
        unreachable!()
    };
    match f.flavor {
        ast::FunctionFlavor::Unsafe => FunctionBoundary::Unsafe,
        ast::FunctionFlavor::ExternC if f.body.is_some() => FunctionBoundary::CExport,
        ast::FunctionFlavor::ExternC => FunctionBoundary::CImport,
        _ => FunctionBoundary::Safe,
    }
}

pub(super) fn function_signature(f: &CheckedFunction) -> CallableSignature {
    CallableSignature {
        effects: CallableEffects {
            lending: f.lending.clone(),
            ..CallableEffects::new(&f.params, f.from_sources.clone())
        },
        abi: f.boundary.abi(),
        owned: false,
        send: false,
        share: false,
        mode: CallableMode::Serial,
        params: f.params.iter().map(|p| (p.intent, p.ty.clone())).collect(),
        result: f.call_type(),
    }
}

pub(super) fn widens_safety(want: &Type, got: &Type) -> bool {
    matches!((want, got), (Type::FnPointer(w), Type::FnPointer(g))
        if w.abi == CallableAbi::Unsafe && g.abi == CallableAbi::Native
            && w.params == g.params && w.result == g.result && w.effects == g.effects)
}

pub(super) fn validate_header(f: &ast::Function, method: bool, span: Span) -> Result<()> {
    let reserved =
        f.name == "main" || f.name.starts_with("vero_fn_") || f.name.starts_with("__vero_");
    if reserved
        || !f
            .name
            .bytes()
            .enumerate()
            .all(|(i, c)| c == b'_' || c.is_ascii_alphabetic() || (i != 0 && c.is_ascii_digit()))
    {
        return Err(invalid(span, "invalid or reserved extern C symbol name"));
    }
    if method
        || !f.generics.is_empty()
        || !f.predicates.is_empty()
        || f.from.is_some()
        || f.requires.is_some()
        || matches!(
            f.result.as_ref().map(|t| &t.kind),
            Some(TypeKind::Fallible(..))
        )
    {
        return Err(invalid(
            span,
            "extern C requires a non-generic module function without a fallible result, from, or requires clause",
        ));
    }
    Ok(())
}

pub(super) fn validate_signature(
    program: &CheckedProgram,
    sig: &CallableSignature,
    span: Span,
) -> Result<()> {
    c_signature(program, sig, span, &mut BTreeSet::new(), 0)
}

fn c_signature(
    program: &CheckedProgram,
    sig: &CallableSignature,
    span: Span,
    active: &mut BTreeSet<Type>,
    depth: usize,
) -> Result<()> {
    for (intent, ty) in &sig.params {
        if *intent != ParamIntent::Read {
            return Err(invalid(
                span,
                "extern C parameters are by value; use raw pointers for indirect access",
            ));
        }
        c_type(program, ty, span, active, depth)?;
    }
    if sig.result != Type::Void {
        c_type(program, &sig.result, span, active, depth)?;
    }
    Ok(())
}

fn c_type(
    program: &CheckedProgram,
    ty: &Type,
    span: Span,
    active: &mut BTreeSet<Type>,
    depth: usize,
) -> Result<()> {
    if depth > 64 {
        return Err(Diagnostic::new(
            "V0502",
            DiagClass::ImplementationLimit,
            "C layout nesting exceeds 64 levels",
        )
        .at(span));
    }
    if ty.is_atomic_scalar() || matches!(ty, Type::F32 | Type::F64) {
        return Ok(());
    }
    match ty {
        Type::RawPtr(_, elem) if **elem == Type::CVoid => Ok(()),
        Type::RawPtr(_, elem) => c_type(program, elem, span, active, depth + 1),
        Type::FnPointer(sig) if sig.abi == CallableAbi::C => {
            c_signature(program, sig, span, active, depth + 1)
        }
        Type::Struct(id, args)
            if program.structs[id.0].repr_c && !program.structs[id.0].fields.is_empty() =>
        {
            if active.insert(ty.clone()) {
                for field in &program.structs[id.0].fields {
                    c_type(
                        program,
                        &field.ty.substitute(args),
                        field.span,
                        active,
                        depth + 1,
                    )?;
                }
                active.remove(ty);
            }
            Ok(())
        }
        _ => Err(invalid(
            span,
            format!(
                "{} is not C-compatible; use C scalars, raw pointers, or a nonempty @repr(C) struct with C-compatible fields",
                ty.display_name(program)
            ),
        )),
    }
}

pub(super) fn validate_symbols(program: &CheckedProgram) -> Result<()> {
    let mut symbols = BTreeMap::new();
    for f in &program.functions {
        if f.boundary.abi() != CallableAbi::C {
            continue;
        }
        let sig = function_signature(f);
        let (previous, definition, span) = symbols
            .entry(&f.name)
            .or_insert_with(|| (sig.clone(), false, f.span));
        if *previous != sig || (*definition && f.boundary == FunctionBoundary::CExport) {
            let mut diagnostic = invalid(
                f.span,
                format!("conflicting declarations of extern C symbol {}", f.name),
            );
            diagnostic
                .related
                .push((*span, "previous C declaration".into()));
            return Err(diagnostic);
        }
        *definition |= f.boundary == FunctionBoundary::CExport;
    }
    Ok(())
}
