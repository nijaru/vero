//! Declaration-owned value facts; inline layout and borrowed schemas are separate.
use crate::ir::{CheckedProgram, Ty, loans::Access};
use crate::source::{Diagnostic, Result, Span};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

#[derive(Clone, Copy, PartialEq, Eq)]
struct Properties {
    copyable: bool,
    needs_drop: bool,
    contains_borrow: bool,
    must_use: bool,
    has_drop_hook: bool,
}

impl Properties {
    const COPY: Self = Self {
        copyable: true,
        needs_drop: false,
        contains_borrow: false,
        must_use: false,
        has_drop_hook: false,
    };

    fn include(&mut self, child: Self) {
        self.copyable &= child.copyable;
        self.needs_drop |= child.needs_drop;
        self.contains_borrow |= child.contains_borrow;
        self.has_drop_hook |= child.has_drop_hook;
    }
}

fn nominal(program: &CheckedProgram, ty: &Ty) -> Option<usize> {
    match ty {
        Ty::Record(id, _) => Some(*id),
        Ty::Enum(id, _) => Some(program.records.len() + id),
        _ => None,
    }
}

fn children(program: &CheckedProgram, id: usize) -> impl Iterator<Item = &Ty> {
    let (record, enumeration) = if id < program.records.len() {
        (Some(&program.records[id]), None)
    } else {
        (None, Some(&program.enums[id - program.records.len()]))
    };
    record
        .into_iter()
        .flat_map(|record| record.fields.iter().map(|field| &field.ty))
        .chain(enumeration.into_iter().flat_map(|enumeration| {
            enumeration
                .variants
                .iter()
                .filter_map(|(_, ty)| ty.as_ref())
        }))
}

fn dependencies(program: &CheckedProgram, ty: &Ty, through_list: bool, out: &mut BTreeSet<usize>) {
    dependency_visit(program, ty, through_list, out, &mut BTreeSet::new());
}

fn dependency_visit(
    program: &CheckedProgram,
    ty: &Ty,
    through_list: bool,
    out: &mut BTreeSet<usize>,
    seen: &mut BTreeSet<Ty>,
) {
    if !seen.insert(ty.clone()) {
        return;
    }
    if let Some(id) = nominal(program, ty) {
        let parameterized = match ty {
            Ty::Record(id, _) => !program.records[*id].parameters.types.is_empty(),
            Ty::Enum(id, _) => !program.enums[*id].parameters.types.is_empty(),
            _ => unreachable!(),
        };
        if parameterized {
            let fields = match ty {
                Ty::Record(record, _) => (0..program.records[*record].fields.len())
                    .map(|field| program.field_type(ty, field))
                    .collect::<Vec<_>>(),
                Ty::Enum(enumeration, _) => (0..program.enums[*enumeration].variants.len())
                    .filter_map(|variant| program.variant_type(ty, variant))
                    .collect(),
                _ => unreachable!(),
            };
            for field in fields {
                dependency_visit(program, &field, through_list, out, seen);
            }
        } else {
            out.insert(id);
        }
    } else {
        match ty {
            Ty::Tuple(items) => {
                for item in items {
                    dependency_visit(program, item, through_list, out, seen);
                }
            }
            Ty::List(item) if through_list => {
                dependency_visit(program, item, through_list, out, seen)
            }
            Ty::Result(ok, error) => {
                dependency_visit(program, ok, through_list, out, seen);
                dependency_visit(program, error, through_list, out, seen);
            }
            // References describe values, not inline layout or owned cleanup.
            _ => {}
        }
    }
}

fn properties(program: &CheckedProgram, ty: &Ty, facts: &[Properties]) -> Properties {
    property_visit(program, ty, facts, &mut BTreeMap::new())
}

fn property_visit(
    program: &CheckedProgram,
    ty: &Ty,
    facts: &[Properties],
    memo: &mut BTreeMap<Ty, Properties>,
) -> Properties {
    if let Some(result) = memo.get(ty) {
        return *result;
    }
    if let Some(id) = nominal(program, ty) {
        let (parameterized, destructor, marker, copy_marker, fields) = match ty {
            Ty::Record(record, _) => {
                let declaration = &program.records[*record];
                (
                    !declaration.parameters.types.is_empty(),
                    declaration.destructor,
                    declaration.marker,
                    declaration.copy_marker,
                    (0..declaration.fields.len())
                        .map(|field| program.field_type(ty, field))
                        .collect::<Vec<_>>(),
                )
            }
            Ty::Enum(enumeration, _) => {
                let declaration = &program.enums[*enumeration];
                (
                    !declaration.parameters.types.is_empty(),
                    declaration.destructor,
                    declaration.marker,
                    declaration.copy_marker,
                    (0..declaration.variants.len())
                        .filter_map(|variant| program.variant_type(ty, variant))
                        .collect(),
                )
            }
            _ => unreachable!(),
        };
        if !parameterized {
            return facts[id];
        }
        let mut result = Properties::COPY;
        result.copyable = copy_marker;
        result.needs_drop = destructor.is_some();
        result.has_drop_hook = destructor.is_some();
        for field in fields {
            result.include(property_visit(program, &field, facts, memo));
        }
        result.must_use = marker;
        memo.insert(ty.clone(), result);
        return result;
    }
    let mut result = Properties::COPY;
    match ty {
        Ty::Parameter(parameter) => {
            result.copyable = program.parameter_copyable(*parameter);
            result.needs_drop = !result.copyable;
            result.has_drop_hook = !result.copyable;
            result.contains_borrow = true;
        }
        Ty::Tuple(items) => {
            for item in items {
                result.include(property_visit(program, item, facts, memo));
            }
        }
        Ty::Bytes | Ty::TextBacking => {
            result.copyable = false;
            result.needs_drop = true;
        }
        Ty::ByteView(_) | Ty::TextView(_) => result.contains_borrow = true,
        Ty::Reference { access, .. } => {
            result.copyable = *access == Access::Shared;
            result.contains_borrow = true;
        }
        Ty::Slice(item) => {
            result.copyable = false;
            result.contains_borrow = property_visit(program, item, facts, memo).contains_borrow;
        }
        Ty::List(item) => {
            let item = property_visit(program, item, facts, memo);
            result.copyable = false;
            result.needs_drop = true;
            result.contains_borrow = item.contains_borrow;
            result.has_drop_hook = item.has_drop_hook;
        }
        Ty::Result(ok, error) => {
            result.include(property_visit(program, ok, facts, memo));
            result.include(property_visit(program, error, facts, memo));
            result.must_use = true;
        }
        _ => {}
    }
    memo.insert(ty.clone(), result);
    result
}

pub(super) fn nominals(
    program: &mut CheckedProgram,
    record_spans: &[Span],
    enum_spans: &[Span],
) -> Result<()> {
    let count = program.records.len() + program.enums.len();
    let spans = record_spans
        .iter()
        .chain(enum_spans)
        .copied()
        .collect::<Vec<_>>();
    check_generic_recursion(program, &spans)?;
    let graph = (0..count)
        .map(|id| {
            let mut edges = BTreeSet::new();
            for ty in children(program, id) {
                dependencies(program, ty, false, &mut edges);
            }
            edges
        })
        .collect::<Vec<_>>();
    acyclic(
        &graph,
        &spans,
        "T001",
        "recursive type has infinite inline layout",
    )?;

    let mut parents = vec![BTreeSet::new(); count];
    for id in 0..count {
        let mut edges = BTreeSet::new();
        for ty in children(program, id) {
            dependencies(program, ty, true, &mut edges);
        }
        for child in edges {
            parents[child].insert(id);
        }
    }
    // Copy is a greatest fixed point; the other facts are least fixed points.
    // Each bit changes at most once, and only dependent declarations are revisited.
    let mut facts = vec![Properties::COPY; count];
    let mut queued = vec![true; count];
    let mut pending = (0..count).collect::<VecDeque<_>>();
    while let Some(id) = pending.pop_front() {
        queued[id] = false;
        let (destructor, marker, copy_marker) = if id < program.records.len() {
            (
                program.records[id].destructor,
                program.records[id].marker,
                program.records[id].copy_marker,
            )
        } else {
            let declaration = &program.enums[id - program.records.len()];
            (
                declaration.destructor,
                declaration.marker,
                declaration.copy_marker,
            )
        };
        let mut next = Properties::COPY;
        next.copyable = copy_marker;
        next.needs_drop = destructor.is_some();
        next.has_drop_hook = destructor.is_some();
        for ty in children(program, id) {
            next.include(properties(program, ty, &facts));
        }
        next.must_use = marker;
        if facts[id] != next {
            facts[id] = next;
            for &parent in &parents[id] {
                if !queued[parent] {
                    queued[parent] = true;
                    pending.push_back(parent);
                }
            }
        }
    }
    for (id, fact) in facts.iter().enumerate() {
        if id < program.records.len() {
            let declaration = &mut program.records[id];
            declaration.copyable = fact.copyable;
            declaration.needs_drop = fact.needs_drop;
            declaration.contains_borrow = fact.contains_borrow;
            declaration.must_use = fact.must_use;
            declaration.has_drop_hook = fact.has_drop_hook;
        } else {
            let declaration = &mut program.enums[id - program.records.len()];
            declaration.copyable = fact.copyable;
            declaration.needs_drop = fact.needs_drop;
            declaration.contains_borrow = fact.contains_borrow;
            declaration.must_use = fact.must_use;
            declaration.has_drop_hook = fact.has_drop_hook;
        }
    }
    // A marker is conditional on unknown stored parameters, but cannot
    // promise Copy for a known affine field or any custom Drop.
    for (id, span) in spans.iter().enumerate() {
        let (marker, destructor, ty) = if id < program.records.len() {
            let record = &program.records[id];
            (
                record.copy_marker,
                record.destructor,
                Ty::Record(
                    id,
                    record
                        .parameters
                        .rigid_arguments(crate::ir::origins::Owner::Record(id)),
                ),
            )
        } else {
            let enum_id = id - program.records.len();
            let enumeration = &program.enums[enum_id];
            (
                enumeration.copy_marker,
                enumeration.destructor,
                Ty::Enum(
                    enum_id,
                    enumeration
                        .parameters
                        .rigid_arguments(crate::ir::origins::Owner::Enum(enum_id)),
                ),
            )
        };
        if marker
            && (destructor.is_some() || super::parameters::known_copy(program, &ty) == Some(false))
        {
            return Err(Diagnostic::new(
                *span,
                "T001",
                "@derive(Copy) requires Copy fields and payloads and forbids custom Drop",
            ));
        }
    }
    // Owned descriptor paths still need finite schemas. Do not unfold a cycle
    // containing borrowed leaves before the existing reference/Ex checks run.
    let graph = (0..count)
        .map(|id| {
            let mut edges = BTreeSet::new();
            if facts[id].contains_borrow {
                for ty in children(program, id) {
                    dependencies(program, ty, true, &mut edges);
                }
                edges.retain(|&child| facts[child].contains_borrow);
            }
            edges
        })
        .collect::<Vec<_>>();
    acyclic(
        &graph,
        &spans,
        "T010",
        "recursive borrowed data needs finite alias summaries; not supported yet",
    )
}

fn check_generic_recursion(program: &CheckedProgram, spans: &[Span]) -> Result<()> {
    let count = program.records.len() + program.enums.len();
    let graph = (0..count)
        .map(|id| {
            let mut edges = BTreeSet::new();
            let mut pending = children(program, id).collect::<Vec<_>>();
            while let Some(ty) = pending.pop() {
                if let Some(child) = nominal(program, ty) {
                    edges.insert(child);
                }
                pending.extend(ty.terms());
            }
            edges
        })
        .collect::<Vec<_>>();
    for id in 0..count {
        let parameterized = if id < program.records.len() {
            !program.records[id].parameters.types.is_empty()
        } else {
            !program.enums[id - program.records.len()]
                .parameters
                .types
                .is_empty()
        };
        if !parameterized {
            continue;
        }
        let mut seen = BTreeSet::new();
        let mut pending = graph[id].iter().copied().collect::<Vec<_>>();
        while let Some(child) = pending.pop() {
            if child == id {
                return Err(Diagnostic::new(
                    spans[id],
                    "T010",
                    "recursive parameterized data needs instance-aware recursive schemas; not supported yet",
                ));
            }
            if seen.insert(child) {
                pending.extend(graph[child].iter().copied());
            }
        }
    }
    Ok(())
}

fn acyclic(
    graph: &[BTreeSet<usize>],
    spans: &[Span],
    code: &'static str,
    message: &'static str,
) -> Result<()> {
    #[derive(Clone, Copy)]
    enum State {
        New,
        Active,
        Done,
    }
    let mut states = vec![State::New; graph.len()];
    for id in 0..graph.len() {
        let mut pending = vec![(id, false)];
        while let Some((id, leaving)) = pending.pop() {
            if leaving {
                states[id] = State::Done;
                continue;
            }
            match states[id] {
                State::Done => continue,
                State::Active => return Err(Diagnostic::new(spans[id], code, message)),
                State::New => {}
            }
            states[id] = State::Active;
            pending.push((id, true));
            pending.extend(graph[id].iter().rev().map(|&child| (child, false)));
        }
    }
    Ok(())
}
