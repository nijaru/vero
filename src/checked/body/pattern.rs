use super::closure::is_scoped_callable;
use super::construct::substitute_payload;
use super::*;

impl Body<'_, '_> {
    pub(super) fn pattern_value(
        &mut self,
        expr: &ast::Expr,
        expected: Option<&Type>,
        destructure: bool,
    ) -> Result<CheckedExpr> {
        let value = self.expr(expr, expected)?;
        // A simple local binding can name a fresh environment without
        // acquiring an escaping value or aliasing a callable parameter.
        if !destructure && value.is_scoped_closure_literal() {
            return Ok(value);
        }
        self.acquire_pattern_value(value, destructure)
    }

    pub(super) fn acquire_pattern_value(
        &self,
        mut value: CheckedExpr,
        destructure: bool,
    ) -> Result<CheckedExpr> {
        if matches!(value.ty, Type::Dyn(_)) {
            return Err(invalid(
                value.span,
                "a bare dyn place cannot be used as a pattern value",
            ));
        }
        if destructure
            && !is_scoped_callable(&value.ty)
            && value.place().is_some()
            && value.acquisition.is_none()
            && !self.is_copy(&value.ty)
        {
            value.acquisition = Some(Acquisition::MatchRead);
            Ok(value)
        } else {
            self.own(value)
        }
    }

    pub(super) fn sum_value(
        &mut self,
        source: &ast::Expr,
        expected: Option<&Type>,
    ) -> Result<CheckedExpr> {
        let value = self.expr(source, expected)?;
        self.acquire_sum_value(value)
    }

    pub(super) fn acquire_sum_value(&self, value: CheckedExpr) -> Result<CheckedExpr> {
        if value.place().is_some() && value.acquisition.is_none() && !self.is_copy(&value.ty) {
            return Err(Diagnostic::invalid(
                "V1002",
                "extracting an affine payload from a named wrapper requires take",
            )
            .at(value.span));
        }
        self.own(value)
    }

    pub(super) fn pattern_for_value(
        &mut self,
        pattern: &ast::Pattern,
        ty: &Type,
        value: &CheckedExpr,
        mutable: bool,
    ) -> Result<CheckedPattern> {
        let start = self.locals.len();
        let pattern = self.pattern(pattern, ty, mutable)?;
        if value.acquisition == Some(Acquisition::MatchRead) {
            for index in start..self.locals.len() {
                let borrowed = !self.is_copy(&self.locals[index].ty.clone());
                self.locals[index].borrowed = borrowed;
                self.locals[index].mutable &= !borrowed;
            }
        } else {
            self.check_drop_pattern(&pattern)?;
        }
        Ok(pattern)
    }

    fn check_drop_pattern(&self, pattern: &CheckedPattern) -> Result<bool> {
        let mut moves_field = false;
        match &pattern.kind {
            CheckedPatternKind::Bind(_) => return Ok(!self.is_copy(&pattern.ty)),
            CheckedPatternKind::Tuple(fields) => {
                for field in fields {
                    moves_field |= self.check_drop_pattern(field)?;
                }
            }
            CheckedPatternKind::Record(_, fields) | CheckedPatternKind::Variant(_, fields) => {
                for (_, field) in fields {
                    moves_field |= self.check_drop_pattern(field)?;
                }
            }
            _ => {}
        }
        if moves_field
            && ownership::may_have_custom_drop(self.program(), &self.env.generics, &pattern.ty)
        {
            return Err(ownership::partial_drop_move(pattern.span));
        }
        Ok(moves_field)
    }

    pub(super) fn condition(&mut self, condition: &ast::Condition) -> Result<CheckedCondition> {
        Ok(match condition {
            Condition::Value(expr) => CheckedCondition::Value(self.expr(expr, Some(&Type::Bool))?),
            Condition::Let(pattern, expr) => {
                let value = self.pattern_value(expr, None, true)?;
                CheckedCondition::Let(
                    self.pattern_for_value(pattern, &value.ty, &value, false)?,
                    value,
                )
            }
        })
    }

    pub(super) fn arm_head(
        &mut self,
        arm: &ast::Arm,
        ty: &Type,
        source: &CheckedExpr,
    ) -> Result<(CheckedPattern, Option<CheckedExpr>)> {
        self.scopes.push(BTreeMap::new());
        let start = self.locals.len();
        let pattern = self.pattern_for_value(&arm.pattern, ty, source, false)?;
        let guard_bindings: Vec<_> = (start..self.locals.len())
            .map(LocalId)
            .filter(|id| !self.is_copy(&self.locals[id.0].ty.clone()))
            .collect();
        self.guard_bindings.extend(guard_bindings.iter().copied());
        let guard = arm
            .guard
            .as_ref()
            .map(|expr| self.expr(expr, Some(&Type::Bool)))
            .transpose()?;
        for id in guard_bindings {
            self.guard_bindings.remove(&id);
        }
        Ok((pattern, guard))
    }

    pub(super) fn pattern(
        &mut self,
        pattern: &ast::Pattern,
        ty: &Type,
        mutable: bool,
    ) -> Result<CheckedPattern> {
        let mut names = BTreeSet::new();
        self.pattern_inner(pattern, ty, mutable, &mut names)
    }

    fn pattern_inner(
        &mut self,
        pattern: &ast::Pattern,
        ty: &Type,
        mutable: bool,
        names: &mut BTreeSet<String>,
    ) -> Result<CheckedPattern> {
        let ty = self.normalize(ty);
        let span = pattern.span;
        // A unit constructor of the scrutinee tests its tag. Treating it
        // as a binding would silently shadow every subsequent arm.
        let unit_variant = |name: &str| match &ty {
            Type::Enum(id, _) => self.program().enums[id.0]
                .variants
                .iter()
                .any(|v| v.name == name && matches!(v.payload, VariantPayload::Unit)),
            _ => false,
        };
        let kind = match &pattern.kind {
            P::Wildcard => Pat::Wildcard,
            P::Literal(lit) | P::Negative(lit) => {
                let (actual, val) =
                    literal(lit, Some(&ty), matches!(pattern.kind, P::Negative(_)), span)?;
                self.expect(span, &actual, Some(&ty))?;
                Pat::Literal(val)
            }
            P::Range {
                inclusive,
                start,
                end,
            } => {
                if ty.integer_bounds().is_none() {
                    return Err(invalid(span, "range pattern requires an integer scrutinee"));
                }
                let start = self.range_endpoint(start, &ty)?;
                let end = self.range_endpoint(end, &ty)? - i128::from(!inclusive);
                if start > end {
                    return Err(invalid(span, "range pattern is empty or reversed"));
                }
                Pat::IntegerRange(start, end)
            }
            P::Path {
                contextual: false,
                names: path,
            } if path.len() == 1
                && crate::checked::binds_local(&path[0])
                && !unit_variant(&path[0]) =>
            {
                let name = &path[0];
                if !names.insert(name.clone()) {
                    return Err(invalid(span, "duplicate pattern binding"));
                }
                Pat::Bind(self.bind_local(name, ty.clone(), mutable, span)?)
            }
            P::Path { .. } | P::Constructor(..) => {
                let (head, parts) = match &pattern.kind {
                    P::Constructor(head, args) => (head.as_ref(), args.as_slice()),
                    _ => (pattern, &[][..]),
                };
                let (_, variant, payload, _) = self.pattern_variant(head, &ty)?;
                let types = match payload {
                    VariantPayload::Unit
                        if parts.is_empty() && matches!(pattern.kind, P::Constructor(..)) =>
                    {
                        return Err(super::construct::unit_variant_call(span));
                    }
                    VariantPayload::Unit => Vec::new(),
                    VariantPayload::Tuple(types)
                        if types.is_empty() && matches!(pattern.kind, P::Path { .. }) =>
                    {
                        return Err(invalid(
                            span,
                            "a positional variant pattern requires parentheses",
                        )
                        .hint("Add () after the variant name."));
                    }
                    VariantPayload::Tuple(types) => types,
                    _ => return Err(invalid(span, "variant requires a record pattern")),
                };
                if parts.len() != types.len() {
                    return Err(invalid(span, "incorrect variant pattern arity"));
                }
                let parts = parts
                    .iter()
                    .zip(&types)
                    .enumerate()
                    .map(|(i, (part, ty))| Ok((i, self.pattern_inner(part, ty, mutable, names)?)))
                    .collect::<Result<_>>()?;
                Pat::Variant(variant, parts)
            }
            P::Tuple(parts) => {
                if parts.is_empty() && ty == Type::Void {
                    Pat::Wildcard
                } else {
                    let Type::Tuple(types) = &ty else {
                        return Err(invalid(span, "tuple pattern requires a tuple"));
                    };
                    if parts.len() != types.len() {
                        return Err(invalid(span, "incorrect tuple pattern arity"));
                    }
                    Pat::Tuple(
                        parts
                            .iter()
                            .zip(types)
                            .map(|(part, ty)| self.pattern_inner(part, ty, mutable, names))
                            .collect::<Result<_>>()?,
                    )
                }
            }
            P::Record(head, parts) => {
                let (fields, owner, variant) = if let Type::Struct(id, args) = &ty {
                    let P::Path {
                        contextual: false,
                        names: path,
                    } = &head.kind
                    else {
                        return Err(invalid(head.span, "expected a struct name"));
                    };
                    let names_ref: Vec<&str> = path.iter().map(String::as_str).collect();
                    let matches_self = names_ref.as_slice() == ["Self"]
                        && matches!(&self.env.self_ty, Some(Type::Struct(sid, _)) if sid == id);
                    if !matches_self {
                        let decl = self.checker.lookup_decl(head.span, &names_ref)?;
                        if !matches!(decl, Some(Declaration::Struct(found)) if found == *id) {
                            return Err(invalid(
                                head.span,
                                "record pattern names a different struct",
                            ));
                        }
                    }
                    let s = &self.program().structs[id.0];
                    let fields: Vec<CheckedField> = s
                        .fields
                        .iter()
                        .map(|f| CheckedField {
                            name: f.name.clone(),
                            is_pub: f.is_pub,
                            ty: f.ty.substitute_and_normalize(
                                self.program(),
                                &self.env.generics,
                                args,
                            ),
                            span: f.span,
                        })
                        .collect();
                    (fields, s.span, None)
                } else {
                    let (_, variant, payload, owner) = self.pattern_variant(head, &ty)?;
                    let VariantPayload::Record(fields) = payload else {
                        return Err(invalid(span, "expected a record payload"));
                    };
                    (fields, owner, Some(variant))
                };
                let mut seen = BTreeSet::new();
                let mut rest = false;
                let mut values = Vec::new();
                for (name, pat) in parts {
                    if matches!(pat.kind, P::Rest) {
                        if rest {
                            return Err(invalid(pat.span, "duplicate rest pattern"));
                        }
                        rest = true;
                        continue;
                    }
                    let (index, field) = self.visible_field(&fields, owner, name, pat.span)?;
                    if !seen.insert(index) {
                        return Err(invalid(pat.span, "duplicate field pattern"));
                    }
                    values.push((index, self.pattern_inner(pat, &field.ty, mutable, names)?));
                }
                if !rest && fields.len() != values.len() {
                    return Err(invalid(span, "record pattern needs every field or .."));
                }
                match (&ty, variant) {
                    (Type::Struct(id, _), _) => {
                        for (index, _) in &values {
                            self.checker
                                .note_field(span, &fields[*index].name, *id, *index);
                        }
                        Pat::Record(*id, values)
                    }
                    (_, Some(id)) => Pat::Variant(id, values),
                    _ => unreachable!(),
                }
            }
            _ => return Err(unsupported(span, "pattern")),
        };
        Ok(CheckedPattern { ty, span, kind })
    }

    fn range_endpoint(&mut self, endpoint: &ast::Pattern, ty: &Type) -> Result<i128> {
        let span = endpoint.span;
        let (actual, value) = match &endpoint.kind {
            P::Literal(lit) | P::Negative(lit) => {
                literal(lit, Some(ty), matches!(endpoint.kind, P::Negative(_)), span)?
            }
            P::Path {
                contextual: false,
                names,
            } => {
                let names: Vec<_> = names.iter().map(String::as_str).collect();
                if let [scalar_name, bound @ ("min" | "max")] = names.as_slice()
                    && let Some(actual) = scalar(scalar_name)
                    && let Some((min, max)) = actual.integer_bounds()
                {
                    (
                        actual,
                        Constant::Integer(if *bound == "min" { min } else { max }),
                    )
                } else {
                    let binding = if self.find_local(names[0]).is_none() {
                        self.checker.lookup(span, names.iter().copied())?
                    } else {
                        None
                    };
                    let Some(Binding::Declaration(decl)) = binding else {
                        return Err(invalid(
                            span,
                            "range endpoint must be an integer literal or constant",
                        ));
                    };
                    let Declaration::Const(_) = self.checker.declarations[&decl] else {
                        return Err(invalid(
                            span,
                            "range endpoint must be an integer literal or constant",
                        ));
                    };
                    self.checker.constant(decl)?
                }
            }
            _ => {
                return Err(invalid(
                    span,
                    "range endpoint must be an integer literal or constant",
                ));
            }
        };
        self.expect(span, &actual, Some(ty))?;
        let Constant::Integer(value) = value else {
            unreachable!("typed integer endpoint")
        };
        Ok(value)
    }

    fn pattern_variant(
        &self,
        head: &ast::Pattern,
        expected: &Type,
    ) -> Result<(Type, VariantId, VariantPayload, Span)> {
        let P::Path { contextual, names } = &head.kind else {
            return Err(invalid(head.span, "expected a variant name"));
        };
        let (name, prefix) = names.split_last().unwrap();
        if !*contextual && !prefix.is_empty() {
            let prefix_refs: Vec<&str> = prefix.iter().map(String::as_str).collect();
            let matches_self = prefix_refs.as_slice() == ["Self"]
                && matches!(
                    (&self.env.self_ty, expected),
                    (Some(Type::Enum(a, _)), Type::Enum(b, _)) if a == b
                );
            if !matches_self {
                let Some(decl) = self.checker.lookup_decl(head.span, &prefix_refs)? else {
                    return Err(invalid(head.span, "unknown enum in pattern"));
                };
                if !matches!((decl, expected), (Declaration::Enum(id), Type::Enum(want, _)) if id == *want)
                {
                    return Err(invalid(head.span, "pattern names a different enum"));
                }
            }
        }
        self.variant(Some(expected), name, head.span)
    }

    pub(super) fn irrefutable(&self, pattern: &CheckedPattern) -> bool {
        first_gap(
            self.program(),
            &self.env.generics,
            std::slice::from_ref(&pattern.ty),
            &[vec![Some(pattern)]],
        )
        .is_none()
    }

    pub(super) fn exhaustive(
        &self,
        ty: &Type,
        arms: &[CheckedArm],
        span: Span,
        message: &str,
    ) -> Result<()> {
        let rows: Vec<_> = arms
            .iter()
            .filter(|arm| arm.guard.is_none())
            .map(|arm| vec![Some(&arm.pattern)])
            .collect();
        let Some(gap) = first_gap(
            self.program(),
            &self.env.generics,
            std::slice::from_ref(ty),
            &rows,
        ) else {
            return Ok(());
        };
        let (example, related) = match gap {
            Constructor::Variant(id) => {
                let (name, decl) = match id {
                    VariantId::Enum(id, index) => {
                        let decl = &self.program().enums[id.0];
                        let variant = &decl.variants[index];
                        let target = (!decl.is_builtin && variant.span.file != FileId(u32::MAX))
                            .then(|| {
                                (
                                    variant.span,
                                    format!("variant '.{}' is declared here", variant.name),
                                )
                            });
                        (variant.name.as_str(), target)
                    }
                    VariantId::Some => ("Some", None),
                    VariantId::None => ("None", None),
                    VariantId::Ok => ("Ok", None),
                    VariantId::Err => ("Err", None),
                };
                (format!("not all .{name} cases are covered"), decl)
            }
            Constructor::Bool(value) => (format!("missing {value}"), None),
            Constructor::Integer(n) => (format!("missing {n}"), None),
            Constructor::Product => {
                let mut error = invalid(span, message);
                if let Type::Struct(id, _) = ty.normalize(self.program(), &self.env.generics) {
                    let decl = &self.program().structs[id.0];
                    if decl.span.file != FileId(u32::MAX) {
                        error.related.push((
                            decl.span,
                            format!("struct '{}' is declared here", decl.name),
                        ));
                    }
                }
                return Err(error);
            }
        };
        let mut error = invalid(span, format!("{message}: {example}"));
        if let Some(note) = related {
            error.related.push(note);
        }
        Err(error)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Constructor {
    Variant(VariantId),
    Product,
    Bool(bool),
    Integer(i128),
}

fn interval(pattern: &CheckedPattern) -> Option<(i128, i128)> {
    match pattern.kind {
        Pat::IntegerRange(lo, hi) => Some((lo, hi)),
        Pat::Literal(Constant::Integer(n)) => Some((n, n)),
        _ => None,
    }
}

// Keep the outer constructor when a nested pattern leaves a gap.
fn first_gap(
    program: &CheckedProgram,
    env: &GenericParams,
    types: &[Type],
    rows: &[Vec<Option<&CheckedPattern>>],
) -> Option<Constructor> {
    if rows.is_empty() {
        return (!matches!(types.first(), Some(Type::Never))).then_some(Constructor::Product);
    }
    if rows
        .iter()
        .any(|row| row.iter().all(|pattern| wildcard(*pattern)))
    {
        return None;
    }
    let (first, rest) = types.split_first()?;
    let variants = match first.normalize(program, env) {
        Type::Option(ty) => vec![
            (Constructor::Variant(VariantId::None), vec![]),
            (Constructor::Variant(VariantId::Some), vec![*ty]),
        ],
        Type::Result { ok, err } => vec![
            (Constructor::Variant(VariantId::Ok), vec![*ok]),
            (Constructor::Variant(VariantId::Err), vec![*err]),
        ],
        Type::Enum(id, args) => program.enums[id.0]
            .variants
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let payload = substitute_payload(program, env, &v.payload, &args);
                let field_types = match payload {
                    VariantPayload::Unit => Vec::new(),
                    VariantPayload::Tuple(ts) => ts,
                    VariantPayload::Record(fs) => fs.into_iter().map(|f| f.ty).collect(),
                };
                (Constructor::Variant(VariantId::Enum(id, i)), field_types)
            })
            .collect(),
        Type::Struct(id, args) => vec![(
            Constructor::Product,
            program.structs[id.0]
                .fields
                .iter()
                .map(|f| f.ty.substitute_and_normalize(program, env, &args))
                .collect(),
        )],
        Type::Tuple(types) => vec![(Constructor::Product, types)],
        Type::Bool => vec![
            (Constructor::Bool(false), vec![]),
            (Constructor::Bool(true), vec![]),
        ],
        Type::Never => return None,
        ty if let Some((min, max)) = ty.integer_bounds() => {
            // Coverage is constant between endpoints. Check one representative
            // per partition, including any gaps before, between, or after arms.
            let mut starts = BTreeSet::from([min]);
            for (lo, hi) in rows.iter().filter_map(|row| row[0].and_then(interval)) {
                starts.insert(lo);
                if hi < max {
                    starts.insert(hi + 1);
                }
            }
            starts
                .into_iter()
                .map(|n| (Constructor::Integer(n), vec![]))
                .collect()
        }
        _ => {
            let rows: Vec<_> = rows
                .iter()
                .filter(|row| wildcard(row[0]))
                .map(|row| row[1..].to_vec())
                .collect();
            return (rows.is_empty() || first_gap(program, env, rest, &rows).is_some())
                .then_some(Constructor::Product);
        }
    };
    variants.into_iter().find_map(|(tag, mut fields)| {
        let rows: Vec<_> = rows
            .iter()
            .filter_map(|row| {
                let mut expanded = vec![None; fields.len()];
                if let Some(pattern) = row[0].filter(|p| !wildcard(Some(p))) {
                    match &pattern.kind {
                        Pat::Variant(id, values) if tag == Constructor::Variant(*id) => {
                            for (index, value) in values {
                                expanded[*index] = Some(value);
                            }
                        }
                        Pat::Tuple(values) if tag == Constructor::Product => {
                            expanded
                                .iter_mut()
                                .zip(values)
                                .for_each(|(field, value)| *field = Some(value));
                        }
                        Pat::Record(_, values) if tag == Constructor::Product => {
                            for (index, value) in values {
                                expanded[*index] = Some(value);
                            }
                        }
                        Pat::Literal(Constant::Bool(value)) if tag == Constructor::Bool(*value) => {
                        }
                        _ if matches!(tag, Constructor::Integer(n) if interval(pattern).is_some_and(|(lo, hi)| (lo..=hi).contains(&n))) => {}
                        _ => return None,
                    }
                }
                expanded.extend_from_slice(&row[1..]);
                Some(expanded)
            })
            .collect();
        fields.extend_from_slice(rest);
        first_gap(program, env, &fields, &rows).map(|_| tag)
    })
}

fn wildcard(pattern: Option<&CheckedPattern>) -> bool {
    pattern.is_none_or(|p| matches!(p.kind, Pat::Wildcard | Pat::Bind(_)))
}
