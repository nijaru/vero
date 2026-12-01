use super::Elaborator;
use crate::{
    ast,
    ir::Ty,
    source::{Diagnostic, Result},
};

impl Elaborator<'_> {
    /// Bind the head before elaborating any bracket argument. No failed
    /// application is retried as indexing (or vice versa).
    pub(super) fn classify_brackets(&mut self, syntax: &ast::Expr) -> Result<bool> {
        match &syntax.kind {
            ast::ExprKind::Field(base, _) => return self.classify_brackets(base),
            ast::ExprKind::Bracket { base, arguments } => {
                if !self.classify_brackets(base)? {
                    return Ok(false);
                }
                if matches!(base.kind, ast::ExprKind::ContextualCase(_)) {
                    return Err(Diagnostic::new(
                        syntax.span,
                        "T010",
                        "contextual cases take their application from the expected type",
                    ));
                }
                let declaration = if self.flow.local(base).is_none() && base.path().is_some() {
                    true
                } else if let ast::ExprKind::Field(receiver, name) = &base.kind {
                    // A callable field remains an ordinary value; a method
                    // declaration selects application instead.
                    let ty = self.expr(receiver, None, true, true)?;
                    let ty = self.resolved(&ty);
                    let mut head = &ty;
                    while let Ty::Reference { referent, .. } = head {
                        head = referent;
                    }
                    if matches!(head, Ty::TypeVariable(_)) {
                        return Ok(false);
                    }
                    if self.values.member(&ty, name, base.span)?.is_some() {
                        true
                    } else if matches!(head, Ty::Record(id, _)
                        if self.values.program.records[*id].fields.iter().any(|field| field.name == *name))
                    {
                        false
                    } else if let Ty::Parameter(subject) = head
                        && self
                            .values
                            .names
                            .bound_member(
                                self.values.program,
                                (self.values.module, self.values.function),
                                *subject,
                                name,
                                base.span,
                            )?
                            .is_some()
                    {
                        true
                    } else {
                        self.values
                            .names
                            .trait_member(
                                self.values.program,
                                &ty,
                                name,
                                (self.values.module, self.values.function),
                                None,
                                base.span,
                            )?
                            .is_some()
                    }
                } else {
                    false
                };
                if declaration {
                    if matches!(base.kind, ast::ExprKind::Bracket { .. })
                        && !self.facts.indices.contains(&base.span)
                    {
                        return Err(Diagnostic::new(
                            syntax.span,
                            "T001",
                            "a declaration takes one application",
                        ));
                    }
                    self.facts.indices.remove(&syntax.span);
                    arguments.application(syntax.span)?;
                    for argument in &arguments.terms {
                        if let ast::BracketArg::Term(term) = argument {
                            self.validate_type_form(term)?;
                        }
                    }
                } else {
                    self.facts.indices.insert(syntax.span);
                }
            }
            _ => {}
        }
        Ok(true)
    }

    pub(super) fn declaration_path<'s>(&self, syntax: &'s ast::Expr) -> Result<ast::ValuePath<'s>> {
        fn arguments(checker: &Elaborator<'_>, syntax: &ast::Expr) -> Result<()> {
            match &syntax.kind {
                ast::ExprKind::Field(base, _) => arguments(checker, base)?,
                ast::ExprKind::Bracket {
                    base,
                    arguments: args,
                } => {
                    arguments(checker, base)?;
                    args.application(syntax.span)?;
                    for arg in &args.terms {
                        if let ast::BracketArg::Term(term) = arg {
                            checker.validate_type_form(term)?;
                        }
                    }
                }
                _ => {}
            }
            Ok(())
        }
        if self.flow.local(syntax).is_some() {
            return Err(Diagnostic::new(
                syntax.span,
                "T001",
                "a value binding is not a declaration path",
            ));
        }
        arguments(self, syntax)?;
        syntax.path().ok_or_else(|| {
            Diagnostic::new(
                syntax.span,
                "T001",
                "expected one application per declaration segment",
            )
        })
    }

    pub(super) fn qualified_pattern_path<'s>(
        &self,
        path: &'s ast::ConstructorPath,
        span: crate::source::Span,
    ) -> Result<ast::ValuePath<'s>> {
        match path {
            ast::ConstructorPath::Qualified(path) => self.declaration_path(path),
            ast::ConstructorPath::Contextual(_) => Err(Diagnostic::new(
                span,
                "T001",
                "expected a qualified constructor",
            )),
        }
    }

    fn validate_type_form(&self, term: &ast::Expr) -> Result<()> {
        if self.flow.local(term).is_some() {
            return Err(Diagnostic::new(
                term.span,
                "T001",
                "a value binding cannot be used as a type argument",
            ));
        }
        match &term.kind {
            ast::ExprKind::Tuple(items) => {
                for item in items {
                    self.validate_type_form(item)?;
                }
            }
            ast::ExprKind::Bracket { base, arguments } => {
                self.validate_type_form(base)?;
                for argument in &arguments.terms {
                    if let ast::BracketArg::Term(term) = argument {
                        self.validate_type_form(term)?;
                    }
                }
            }
            ast::ExprKind::Borrow { place, .. } => self.validate_type_form(place)?,
            ast::ExprKind::TypeForm(ty) => self.validate_type_syntax(ty)?,
            _ => {}
        }
        Ok(())
    }

    fn validate_type_syntax(&self, ty: &ast::TypeExpr) -> Result<()> {
        if self.flow.uses.contains_key(&ty.span) {
            return Err(Diagnostic::new(
                ty.span,
                "T001",
                "a value binding cannot be used as a type argument",
            ));
        }
        match &ty.kind {
            ast::TypeExprKind::Tuple(items) => {
                for item in items {
                    self.validate_type_syntax(item)?;
                }
            }
            ast::TypeExprKind::Named { args, .. } => {
                for arg in args.iter().flatten() {
                    if let ast::TypeArg::Type(ty) = arg {
                        self.validate_type_syntax(ty)?;
                    }
                }
            }
            ast::TypeExprKind::Reference { referent, .. } => self.validate_type_syntax(referent)?,
            ast::TypeExprKind::Projection {
                subject, contract, ..
            } => {
                self.validate_type_syntax(subject)?;
                self.validate_type_syntax(contract)?;
            }
            ast::TypeExprKind::FunctionPointer {
                invocation,
                params,
                result,
            } => {
                for bound in invocation.iter().flat_map(|domain| &domain.bounds) {
                    for arg in [&bound.subject, &bound.requirement] {
                        if let ast::TypeArg::Type(ty) = arg {
                            self.validate_type_syntax(ty)?;
                        }
                    }
                }
                for ty in params {
                    self.validate_type_syntax(ty)?;
                }
                self.validate_type_syntax(result)?;
            }
        }
        Ok(())
    }

    pub(super) fn index_type(
        &mut self,
        base: &ast::Expr,
        arguments: &ast::BracketArgs,
        span: crate::source::Span,
    ) -> Result<Ty> {
        let [ast::BracketArg::Term(index)] = arguments.terms.as_slice() else {
            return Err(Diagnostic::new(
                span,
                "T001",
                "indexing requires one native int expression",
            ));
        };
        let base_ty = self.expr(base, None, true, true)?;
        let index_ty = self.expr(
            index,
            Some(&Ty::Integer(crate::ir::IntegerType::Int)),
            true,
            self.inhabited(&base_ty) != Some(false),
        )?;
        self.constrain(
            &index_ty,
            &Ty::Integer(crate::ir::IntegerType::Int),
            index.span,
        )?;
        let mut ty = self.resolved(&base_ty);
        while let Ty::Reference { referent, .. } = ty {
            ty = *referent;
        }
        let item = match ty {
            Ty::List(item) | Ty::Slice(item) | Ty::Array(item, _) => *item,
            Ty::Never => Ty::Never,
            Ty::TypeVariable(_) => return Ok(self.deferred(span)),
            _ => {
                return Err(Diagnostic::new(
                    base.span,
                    "T001",
                    "indexing requires an Array, List, or Slice place",
                ));
            }
        };
        self.facts.index_metadata_places.remove(&span);
        if let Some(place) = self.index_metadata_place(base) {
            self.facts.index_metadata_places.insert(span, place);
        }
        if self.inhabited(&base_ty) == Some(false) || self.inhabited(&index_ty) == Some(false) {
            Ok(Ty::Never)
        } else {
            Ok(item)
        }
    }
}
