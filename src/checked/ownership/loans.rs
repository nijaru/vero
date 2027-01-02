use super::*;

pub(super) fn refine_variant(
    values: &mut Dependencies,
    prefix: &[Part],
    tag: VariantId,
    matches: bool,
) {
    values.retain(|dep| {
        if dep.role == DependencyRole::Provenance
            && dep.component.starts_with(prefix)
            && let Some(Part::Variant(variant)) = dep.component.get(prefix.len())
        {
            (*variant == tag) == matches
        } else {
            true
        }
    });
}

pub(super) fn payload_path(tag: VariantId) -> Path {
    vec![Part::Variant(tag), Part::Field(0)]
}

pub(super) fn alias_backing(origin: BackingOrigin, loan: &Loan, path: &[Part]) -> Footprint {
    let mut backing = loan.backing.clone();
    if !matches!(origin, BackingOrigin::Projection(_)) {
        backing.path.extend(path);
    }
    backing
}

pub(crate) fn may_own_backing(
    program: &CheckedProgram,
    generics: &GenericParams,
    ty: &Type,
) -> bool {
    let owns = |ty: &Type| may_own_backing(program, generics, ty);
    let field =
        |ty: &Type, args: &[Type]| owns(&ty.substitute_and_normalize(program, generics, args));
    match ty {
        Type::Sync(
            SyncKind::Shared | SyncKind::Arc | SyncKind::Mutex | SyncKind::MutexGuard,
            _,
        ) => true,
        // An opaque result can own storage as well as carry loans. Its
        // public dependencies say nothing about the absence of such storage.
        Type::Opaque(..)
        | Type::Text
        | Type::TextBuilder
        | Type::Args
        | Type::FileLines
        | Type::Array { .. }
        | Type::List(_)
        | Type::Deque(_)
        | Type::Map { .. }
        | Type::Table(TableKind::Owned, _)
        | Type::Pool(PoolKind::Pool, _)
        | Type::Box(_)
        | Type::Arena
        | Type::ArenaVal(_)
        | Type::Param(_)
        | Type::AssocProj { .. } => true,
        Type::Callable(sig) => sig.owned,
        // A scoped environment can still own storage alongside its loans.
        Type::Closure(shape) => {
            shape.signature.owned
                || shape.fields.iter().any(|(mode, ty)| {
                    matches!(mode, Acquisition::Move | Acquisition::Copy) && owns(ty)
                })
        }
        Type::Tuple(items) => items.iter().any(owns),
        Type::Option(inner) => owns(inner),
        Type::Result { ok, err } => owns(ok) || owns(err),
        Type::Struct(id, args) => program.structs[id.0]
            .fields
            .iter()
            .any(|f| field(&f.ty, args)),
        Type::Enum(id, args) => {
            program.enums[id.0]
                .variants
                .iter()
                .any(|variant| match &variant.payload {
                    VariantPayload::Unit => false,
                    VariantPayload::Tuple(types) => types.iter().any(|ty| field(ty, args)),
                    VariantPayload::Record(fields) => fields.iter().any(|f| field(&f.ty, args)),
                })
        }
        _ => false,
    }
}
pub(super) fn span_key(span: Span) -> (FileId, u32, u32) {
    (span.file, span.start, span.end)
}

fn part_matches(a: Part, b: Part) -> bool {
    a == b
        || matches!(
            (a, b),
            (Part::Index(None), Part::Index(_)) | (Part::Index(_), Part::Index(None))
        )
}

pub(super) fn starts_with(path: &[Part], prefix: &[Part]) -> bool {
    path.len() >= prefix.len() && path.iter().zip(prefix).all(|(&a, &b)| part_matches(a, b))
}

pub(super) fn definite_prefix(path: &[Part], prefix: &[Part]) -> bool {
    path.starts_with(prefix) && !prefix.contains(&Part::Index(None))
}

pub(super) fn overlaps(program: &CheckedProgram, a: &Footprint, b: &Footprint) -> bool {
    a.root == b.root && paths_overlap(program, &a.path, &b.path)
}

pub(super) fn paths_overlap(program: &CheckedProgram, a: &[Part], b: &[Part]) -> bool {
    for (index, (&left, &right)) in a.iter().zip(b).enumerate() {
        // An unknown index can alias at this level, but later projections
        // still matter (in particular a view slot is not its referent).
        if !part_matches(left, right) {
            return match (left, right) {
                (Part::Field(a), Part::Field(b)) | (Part::Column(a), Part::Column(b)) => a == b,
                (Part::Index(Some(a)), Part::Index(Some(b))) => a == b,
                (Part::Region(a), Part::Region(b)) => a == b,
                (Part::Region(region), Part::Field(field)) => {
                    regions::overlaps_member(program, region, field, &b[index + 1..])
                }
                (Part::Field(field), Part::Region(region)) => {
                    regions::overlaps_member(program, region, field, &a[index + 1..])
                }
                (
                    Part::Split {
                        operation: a,
                        right: left,
                    },
                    Part::Split {
                        operation: b,
                        right,
                    },
                ) => a != b || left == right,
                (
                    Part::SpanWindow {
                        operation: a,
                        start: sa,
                        len: la,
                    },
                    Part::SpanWindow {
                        operation: b,
                        start: sb,
                        len: lb,
                    },
                ) => a != b || !window_disjoint(sa, la, sb, lb),
                (Part::SpanWindow { start, len, .. }, Part::Index(Some(k))) => {
                    !window_excludes(start, len, k)
                }
                (Part::Index(Some(k)), Part::SpanWindow { start, len, .. }) => {
                    !window_excludes(start, len, k)
                }
                (Part::Referent, _) | (_, Part::Referent) => false,
                _ => true,
            };
        }
    }
    let common = a.len().min(b.len());
    !a[common..]
        .iter()
        .chain(&b[common..])
        .any(|part| *part == Part::Referent)
}

fn window_disjoint(sa: Option<i128>, la: Option<i128>, sb: Option<i128>, lb: Option<i128>) -> bool {
    if la == Some(0) || lb == Some(0) {
        return true;
    }
    match (sa, sb) {
        (Some(x), Some(y)) => la.is_some_and(|l| y >= x + l) || lb.is_some_and(|l| x >= y + l),
        _ => false,
    }
}

fn window_excludes(start: Option<i128>, len: Option<i128>, k: i128) -> bool {
    match start {
        Some(s) => k < s || len.is_some_and(|l| k >= s + l),
        None => false,
    }
}

fn project_match(component: &[Part], path: &[Part]) -> Option<(usize, usize)> {
    let (mut ci, mut pi) = (0, 0);
    while ci < component.len() && pi < path.len() {
        match (component[ci], path[pi]) {
            (
                Part::SpanWindow {
                    start: a, len: al, ..
                },
                Part::SpanWindow {
                    start: b, len: bl, ..
                },
            ) if matches!(component.get(ci + 1), Some(Part::Index(None)))
                && matches!(path.get(pi + 1), Some(Part::Index(None))) =>
            {
                if window_disjoint(a, al, b, bl) {
                    return None;
                }
                ci += 2;
                pi += 2;
            }
            (Part::SpanWindow { start, len, .. }, Part::Index(idx))
                if matches!(component.get(ci + 1), Some(Part::Index(None))) =>
            {
                if let Some(k) = idx
                    && window_excludes(start, len, k)
                {
                    return None;
                }
                ci += 2;
                pi += 1;
            }
            (Part::Index(idx), Part::SpanWindow { start, len, .. })
                if matches!(path.get(pi + 1), Some(Part::Index(None))) =>
            {
                if let Some(k) = idx
                    && window_excludes(start, len, k)
                {
                    return None;
                }
                ci += 1;
                pi += 2;
            }
            (a, b) if part_matches(a, b) => {
                ci += 1;
                pi += 1;
            }
            _ => return None,
        }
    }
    Some((ci, pi))
}

pub(super) fn projected(deps: Option<&Dependencies>, path: &[Part]) -> Dependencies {
    let indexed = path.contains(&Part::Index(None))
        && deps.is_some_and(|ds| ds.iter().any(|d| d.lent.is_some()));
    deps.into_iter()
        .flatten()
        .filter(|dep| {
            dep.role == DependencyRole::Provenance
                || (dep.role.is_token() && dep.component.starts_with(path))
        })
        .filter_map(|dep| {
            let mut dep = dep.clone();
            let (ci, pi) = project_match(&dep.component, path)?;
            // Projecting *through* the provider discards its publication.
            // Projecting *to* a provider keeps that provider's own facts.
            if dep.lent.is_some() && pi != path.len() {
                return None;
            }
            if pi == path.len() {
                if indexed {
                    dep.carrier = Some(dep.component[..ci].into());
                }
                dep.component.drain(..ci);
            } else {
                if let Some(loan) = &mut dep.loan {
                    loan.backing.path.extend(column_parts(&path[pi..]));
                }
                dep.component.clear();
            }
            Some(dep)
        })
        .collect()
}

pub(super) fn column_parts(path: &[Part]) -> impl Iterator<Item = Part> + '_ {
    path.iter()
        .copied()
        .filter(|part| matches!(part, Part::Column(_)))
}

pub(super) fn dereferenced(
    deps: Option<&Dependencies>,
    path: &[Part],
    projections: impl IntoIterator<Item = usize>,
) -> Vec<(Footprint, BTreeSet<LoanId>)> {
    let mut results = Vec::new();
    for index in projections {
        for dep in deps.into_iter().flatten() {
            if dep.role == DependencyRole::Provenance
                && starts_with(&path[..index], &dep.component)
                && let Some(loan) = &dep.loan
                && !loan.lifetime_only
            {
                let mut authority = loan.parents.clone();
                authority.insert(loan.id);
                // A span may start at a dynamic offset. Its indices do not identify
                // offsets in the backing array. Preserve only the proven region.
                let mut backing = loan.backing.clone();
                backing
                    .path
                    .extend(column_parts(&path[dep.component.len()..=index]));
                results.push((backing, authority));
            }
        }
    }
    results
}

// Mutating a descriptor may replace it but cannot grant write access to
// bytes it only lends for reading. This also holds for aggregate descriptors
// whose view-bearing components all lend shared access.
pub(crate) fn only_shared_backing(
    program: &CheckedProgram,
    generics: &GenericParams,
    ty: &Type,
) -> bool {
    let shared = |ty: &Type| only_shared_backing(program, generics, ty);
    match ty {
        Type::Str | Type::Span(_) | Type::Table(TableKind::Shared, _) => true,
        Type::Map { key, value } => shared(key) && shared(value),
        Type::Deque(value) | Type::List(value) => shared(value),
        Type::Array { elem, .. } | Type::Option(elem) => shared(elem),
        Type::Struct(id, args) if ty.is_structural_view(program) => program.structs[id.0]
            .fields
            .iter()
            .all(|field| shared(&field.ty.substitute_and_normalize(program, generics, args))),
        Type::Enum(id, args) if ty.is_structural_view(program) => {
            types::enum_payload_types(&program.enums[id.0], args)
                .iter()
                .all(|ty| shared(&ty.normalize(program, generics)))
        }
        Type::Tuple(items) => items.iter().all(shared),
        Type::Result { ok, err } => shared(ok) && shared(err),
        _ => !ty.may_carry_view(program, generics),
    }
}

/// Summarize the same leaves that receive loans at calls, without exporting
/// private paths. An unresolved projection is conservatively a direct carrier.
pub(in crate::checked) fn loan_carriers(
    program: &CheckedProgram,
    generics: &GenericParams,
    ty: &Type,
) -> (bool, BTreeSet<usize>) {
    let mut direct = false;
    let mut parameters = BTreeSet::new();
    for (_, param) in map_carriers(program, generics, ty, |leaf| match leaf {
        Type::Param(i) => Some(*i),
        _ => None,
    }) {
        if let Some(i) = param {
            parameters.insert(i);
        } else {
            direct = true;
        }
    }
    (direct, parameters)
}

pub(super) fn carrier_paths(
    program: &CheckedProgram,
    generics: &GenericParams,
    ty: &Type,
) -> Vec<Path> {
    map_carriers(program, generics, ty, |_| ())
        .into_iter()
        .map(|(path, _)| path)
        .collect()
}

pub(super) fn carrier_shared_only(
    program: &CheckedProgram,
    generics: &GenericParams,
    ty: &Type,
) -> Vec<(Path, bool)> {
    map_carriers_with(program, generics, ty, &|leaf| {
        only_shared_backing(program, generics, leaf)
    })
}

// A descriptor of dependent elements may also carry loans reached
// through those elements. The outer component alone cannot distinguish them.
pub(crate) fn single_exclusive_descriptor(
    program: &CheckedProgram,
    generics: &GenericParams,
    ty: &Type,
) -> bool {
    matches!(
        ty.normalize(program, generics),
        Type::MutSpan(elem) | Type::Mut(elem) | Type::Table(TableKind::Exclusive, elem)
            if !elem.may_carry_view(program, generics)
    )
}

// Exclusive descriptors returned together must be disjoint. This proof
// comes from the result type, not a guess about a callee's split offset.
pub(super) fn result_carriers(
    program: &CheckedProgram,
    generics: &GenericParams,
    ty: &Type,
) -> Vec<(Path, bool)> {
    let is_exclusive = |ty: &Type| match ty {
        Type::Struct(id, _) => program.builtins.net.is_some_and(|net| net.direction(*id)),
        Type::Mut(_) | Type::MutSpan(_) | Type::Table(TableKind::Exclusive, _) => true,
        Type::Opaque(id, _) => matches!(
            program.opaques[id.0].collection,
            Some(
                CollectionView::Simd { mutable: true } | CollectionView::Map(EntryVisit::ValueMut)
            )
        ),
        _ => false,
    };
    map_carriers_with(program, generics, ty, &is_exclusive)
}

pub(super) fn mutable_elements(
    program: &CheckedProgram,
    generics: &GenericParams,
    ty: &Type,
) -> impl Iterator<Item = (Path, Box<Type>)> {
    map_carriers(program, generics, ty, |ty| match ty {
        Type::Mut(elem) | Type::MutSpan(elem) => Some(elem.clone()),
        _ => None,
    })
    .into_iter()
    .filter_map(|(path, elem)| Some((path, elem?)))
}

fn map_carriers<T>(
    program: &CheckedProgram,
    generics: &GenericParams,
    ty: &Type,
    leaf: fn(&Type) -> T,
) -> Vec<(Path, T)> {
    map_carriers_with(program, generics, ty, &leaf)
}

fn map_carriers_with<T>(
    program: &CheckedProgram,
    generics: &GenericParams,
    ty: &Type,
    leaf: &impl Fn(&Type) -> T,
) -> Vec<(Path, T)> {
    let nested = |ty: &Type, prefix: Path| {
        map_carriers_with(program, generics, ty, leaf)
            .into_iter()
            .map(move |(path, value)| {
                let mut extended = prefix.clone();
                extended.extend(path);
                (extended, value)
            })
    };
    // A public source describes the whole result. Attach it to every
    // possible carrier, including fields reached by later selectors.
    // This uses type structure only, never the callee's field assignments.
    match ty {
        Type::Struct(id, args) if ty.is_structural_view(program) => program.structs[id.0]
            .fields
            .iter()
            .enumerate()
            .flat_map(|(i, field)| {
                let ty = field.ty.substitute_and_normalize(program, generics, args);
                nested(&ty, vec![Part::Field(i)])
            })
            .collect(),
        Type::Enum(id, args) if ty.is_structural_view(program) => {
            let mut paths = Vec::new();
            for (index, case) in program.enums[id.0].variants.iter().enumerate() {
                let tag = VariantId::Enum(*id, index);
                for (field, ty) in check::payload_types(&case.payload).into_iter().enumerate() {
                    let ty = ty.substitute_and_normalize(program, generics, args);
                    paths.extend(nested(&ty, vec![Part::Variant(tag), Part::Field(field)]));
                }
            }
            paths
        }
        Type::TaskHandle(result) => std::iter::once((vec![], leaf(ty)))
            .chain(nested(result, vec![Part::TaskResult]))
            .collect(),
        Type::Option(elem) => nested(elem, payload_path(VariantId::Some)).collect(),
        Type::Result { ok, err } => nested(ok, payload_path(VariantId::Ok))
            .chain(nested(err, payload_path(VariantId::Err)))
            .collect(),
        Type::Tuple(items) => items
            .iter()
            .enumerate()
            .flat_map(|(i, ty)| nested(ty, vec![Part::Field(i)]))
            .collect(),
        // A map has the shape of its (K, V) entry, summarized across
        // all slots. These fields are backing paths, not addressable slots.
        Type::Map { key, value } => nested(key, vec![Part::Field(0)])
            .chain(nested(value, vec![Part::Field(1)]))
            .collect(),
        Type::List(elem) if ty.may_carry_view(program, generics) => {
            nested(elem, vec![Part::Index(None)]).collect()
        }
        Type::Array { elem, len } => {
            // Match the stored component of a singleton array exactly. It
            // cannot provide a sibling descriptor to its own writeback.
            let index = (len.as_const_integer() == Some(1)).then_some(0);
            nested(elem, vec![Part::Index(index)]).collect()
        }
        Type::Mut(_) | Type::MutSpan(_) | Type::Table(TableKind::Exclusive, _) => {
            vec![(vec![], leaf(ty))]
        }
        ty if ty.may_carry_view(program, generics) => vec![(vec![], leaf(ty))],
        _ => vec![],
    }
}
