//! Separate result annotations from the stored type. Retain paths in the
//! same coordinates as checked values, including the implicit Result of !.
use super::*;
use LoanProjection::{Field, Variant};

pub(super) type Bound = (Vec<LoanProjection>, Vec<ast::DependencyTerm>);

impl Checker<'_> {
    pub(super) fn result_bounds(
        &self,
        written: &mut ast::Type,
        whole: &[ast::DependencyTerm],
    ) -> Result<Vec<Bound>> {
        let mut bounds = Vec::new();
        self.collect_bounds(written, &mut Vec::new(), &mut bounds)?;
        if !whole.is_empty() {
            if bounds.iter().any(|(_, terms)| !terms.is_empty()) {
                return Err(invalid(
                    written.span,
                    "cannot combine whole and component result dependencies",
                ));
            }
            bounds = vec![(vec![], whole.to_vec())];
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
        let mut terms = Vec::new();
        if let TypeKind::Sourced(inner, sources) = &mut ty.kind {
            terms = std::mem::take(sources);
            ty.kind = std::mem::replace(&mut inner.kind, TypeKind::Void);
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
            TypeKind::Result(ok, err) => {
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
                        ("Option", [TypeArgument::Type(item)]) => {
                            child(item, Some(VariantId::Some), 0)?
                        }
                        ("Result", [TypeArgument::Type(ok), TypeArgument::Type(err)]) => {
                            child(ok, Some(VariantId::Ok), 0)?;
                            child(err, Some(VariantId::Err), 0)?;
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        // Keep unqualified siblings for independent elision, but collapse
        // a subtree with no annotations to one ordinary whole bound.
        if out[start..].iter().any(|(_, terms)| !terms.is_empty()) {
            if !terms.is_empty() {
                return Err(invalid(
                    ty.span,
                    "cannot combine whole and component result dependencies",
                ));
            }
        } else {
            out.truncate(start);
            out.push((path.clone(), terms));
        }
        Ok(())
    }
}

pub(super) fn component<'a>(mut ty: &'a Type, mut path: &[LoanProjection]) -> &'a Type {
    while !path.is_empty() {
        (ty, path) = match (ty, path) {
            (Type::Tuple(items), [Field(i), rest @ ..]) => (&items[*i], rest),
            (Type::Option(t), [Variant(VariantId::Some), Field(0), rest @ ..]) => {
                (t.as_ref(), rest)
            }
            (Type::Result { ok, .. }, [Variant(VariantId::Ok), Field(0), rest @ ..]) => {
                (ok.as_ref(), rest)
            }
            (Type::Result { err, .. }, [Variant(VariantId::Err), Field(0), rest @ ..]) => {
                (err.as_ref(), rest)
            }
            _ => unreachable!("result annotation follows its tuple or wrapper type"),
        };
    }
    ty
}
