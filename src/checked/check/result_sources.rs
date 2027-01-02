//! Separate result annotations from the stored type. Retain paths in the
//! same coordinates as checked values, including the implicit Result of !.
use super::*;
use LoanProjection::{Field, Variant};

pub(super) enum Bound {
    Component {
        path: Vec<LoanProjection>,
        terms: Option<ast::ResultSources>,
    },
    Fields {
        path: Vec<LoanProjection>,
        fields: ast::FieldSources,
    },
}

impl Bound {
    pub(super) fn is_explicit(&self) -> bool {
        match self {
            Self::Component { terms, .. } => terms.is_some(),
            Self::Fields { .. } => true,
        }
    }
}

impl Checker<'_> {
    pub(super) fn result_bounds(
        &self,
        written: &mut ast::Type,
        whole: Option<&ast::ResultSources>,
    ) -> Result<Vec<Bound>> {
        let mut bounds = Vec::new();
        self.collect_bounds(written, &mut Vec::new(), &mut bounds)?;
        if let Some(whole) = whole {
            if bounds.iter().any(Bound::is_explicit) {
                return Err(invalid(
                    written.span,
                    "cannot combine whole and component result dependencies",
                ));
            }
            bounds = vec![Bound::Component {
                path: vec![],
                terms: Some(whole.clone()),
            }];
        }
        Ok(bounds)
    }

    fn collect_bounds(
        &self,
        ty: &mut ast::Type,
        path: &mut Vec<LoanProjection>,
        out: &mut Vec<Bound>,
    ) -> Result<()> {
        let start = out.len();
        let depth = path.len();
        let mut terms = None;
        if let TypeKind::Sourced(inner, sources) = &mut ty.kind {
            terms = Some(ast::ResultSources {
                span: sources.span,
                terms: std::mem::take(&mut sources.terms),
            });
            ty.kind = std::mem::replace(&mut inner.kind, TypeKind::Void);
        }
        let mut fields = None;
        if let TypeKind::FieldSourced(inner, sources) = &mut ty.kind {
            fields = Some(ast::FieldSources {
                span: sources.span,
                fields: std::mem::take(&mut sources.fields),
            });
            ty.kind = std::mem::replace(&mut inner.kind, TypeKind::Void);
        }
        if fields.is_some() && terms.is_some() {
            return Err(invalid(
                ty.span,
                "cannot combine whole and component result dependencies",
            ));
        }
        if let Some(fields) = fields {
            out.push(Bound::Fields {
                path: path.clone(),
                fields,
            });
            return Ok(());
        }
        let mut child = |ty: &mut ast::Type, tag: Option<VariantId>, index| {
            if let Some(tag) = tag {
                path.push(Variant(tag));
            }
            path.push(Field(index));
            self.collect_bounds(ty, path, out)?;
            path.truncate(depth);
            Ok::<_, Diagnostic>(())
        };
        match &mut ty.kind {
            TypeKind::Tuple(items) => {
                for (i, item) in items.iter_mut().enumerate() {
                    child(item, None, i)?;
                }
            }
            TypeKind::Option(item) => child(item, Some(VariantId::Some), 0)?,
            TypeKind::Fallible(ok, err) => {
                child(ok, Some(VariantId::Ok), 0)?;
                child(err, Some(VariantId::Err), 0)?;
            }
            TypeKind::Path(segments) if segments.len() == 1 => {
                let head = &mut segments[0];
                if matches!(head.name.as_str(), "Option" | "Result")
                    && self
                        .lookup(ty.span, [head.name.as_str()].into_iter())?
                        .is_none()
                {
                    match (head.name.as_str(), head.arguments.as_mut_slice()) {
                        ("Option", [TypeArgument::Type(item) | TypeArgument::PathArg(item)]) => {
                            child(item, Some(VariantId::Some), 0)?
                        }
                        (
                            "Result",
                            [
                                TypeArgument::Type(ok) | TypeArgument::PathArg(ok),
                                TypeArgument::Type(err) | TypeArgument::PathArg(err),
                            ],
                        ) => {
                            child(ok, Some(VariantId::Ok), 0)?;
                            child(err, Some(VariantId::Err), 0)?
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        // Keep unqualified siblings for independent elision, but collapse
        // a subtree with no annotations to one ordinary whole bound.
        if out[start..].iter().any(Bound::is_explicit) {
            if terms.is_some() {
                return Err(invalid(
                    ty.span,
                    "cannot combine whole and component result dependencies",
                ));
            }
        } else {
            out.truncate(start);
            out.push(Bound::Component {
                path: path.clone(),
                terms,
            });
        }
        Ok(())
    }
}

// A whole bound and an explicit bound on just one arm have different
// interface identities. Split only when a sibling must remain independent.
pub(super) fn elide_component(
    program: &CheckedProgram,
    env: &GenericParams,
    ty: &Type,
    input: &Type,
    source: DependencySource,
    out: &mut Vec<DependencySource>,
) -> bool {
    if !ty.admits_dependencies(program, env) {
        return true;
    }
    let start = out.len();
    let mut covered = true;
    let mut child = |t: &Type, path: &[LoanProjection]| {
        let mut part = source.clone();
        part.component.extend_from_slice(path);
        covered &= elide_component(program, env, t, input, part, out);
    };
    match ty {
        _ if ty == input => {}
        Type::Str | Type::Span(_) | Type::MutSpan(_) | Type::Mut(_) | Type::Dyn(_)
            if !source.kind.inherited() => {}
        Type::Tuple(parts) => {
            for (i, t) in parts.iter().enumerate() {
                child(t, &[Field(i)]);
            }
        }
        Type::Option(t) => child(t, &[Variant(VariantId::Some), Field(0)]),
        Type::Result { ok, err } => {
            child(ok, &[Variant(VariantId::Ok), Field(0)]);
            child(err, &[Variant(VariantId::Err), Field(0)]);
        }
        _ => return false,
    }
    if covered {
        out.truncate(start);
        out.push(source);
    }
    covered
}

pub(in crate::checked) fn component(
    program: &CheckedProgram,
    generics: &GenericParams,
    ty: &Type,
    mut path: &[LoanProjection],
) -> Type {
    let mut ty = ty.normalize(program, generics);
    while !path.is_empty() {
        ty = ty.normalize(program, generics);
        let (next, rest) = match (&ty, path) {
            (Type::Tuple(items), [Field(i), rest @ ..]) => (items[*i].clone(), rest),
            (Type::Struct(id, args), [Field(i), rest @ ..]) => (
                program.structs[id.0].fields[*i]
                    .ty
                    .substitute_and_normalize(program, generics, args),
                rest,
            ),
            (Type::Option(t), [Variant(VariantId::Some), Field(0), rest @ ..]) => {
                (t.as_ref().clone(), rest)
            }
            (Type::Result { ok, .. }, [Variant(VariantId::Ok), Field(0), rest @ ..]) => {
                (ok.as_ref().clone(), rest)
            }
            (Type::Result { err, .. }, [Variant(VariantId::Err), Field(0), rest @ ..]) => {
                (err.as_ref().clone(), rest)
            }
            _ => unreachable!("result annotation follows its tuple, struct or wrapper type"),
        };
        ty = next;
        path = rest;
    }
    ty
}
