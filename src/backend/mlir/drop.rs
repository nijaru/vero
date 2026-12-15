//! Drop glue for concrete storage. Local and temporary flags record ownership,
//! not bits in the value's representation.

use super::{Function, Module, PoolKind, Span, Type, UNIT, Value, layout};
use crate::checked::{
    CheckedExpr, CheckedExprKind, CheckedPattern, CheckedPatternKind, CheckedPlace, LocalId,
    Projection, SyncKind, TableKind,
};
use crate::diag::{DiagClass, Diagnostic};
use std::collections::BTreeSet;
use std::fmt::Write;

#[derive(Clone)]
pub(super) struct Temporary {
    ptr: Value,
    state: LiveDrop,
}

#[derive(Clone)]
pub(super) struct LiveDrop {
    flag: Value,
    glue: usize,
}

// Each leaf owns exactly the initialized storage covered by its glue. Only
// prefixes of a projected move or reinitialization split; intact subtrees use
// one flag and ordinary glue. Leaves are stored in destruction order.
#[derive(Clone)]
pub(super) enum DropReadiness {
    Whole(LiveDrop),
    Fields(Vec<(Vec<usize>, LiveDrop)>),
}

impl Module<'_> {
    pub(super) fn splittable_fields(&self, ty: &Type) -> Option<usize> {
        if self.drop_hooks.contains_key(ty)
            || self
                .program
                .gpu
                .kind(ty)
                .is_some_and(crate::checked::gpu::GpuType::owns_resource)
        {
            return None;
        }
        match ty {
            Type::Struct(id, _) => Some(self.program.structs[id.0].fields.len()),
            Type::Tuple(fields) => Some(fields.len()),
            _ => None,
        }
    }

    pub(super) fn static_drop_path<'a>(
        &self,
        ty: &Type,
        path: impl IntoIterator<Item = &'a Projection>,
    ) -> Option<Vec<usize>> {
        let mut ty = ty;
        path.into_iter()
            .map(|part| {
                let Projection::Field(index) = *part else {
                    return None;
                };
                self.splittable_fields(ty)?;
                ty = layout::field(self.program, ty, index);
                Some(index)
            })
            .collect()
    }

    pub(super) fn drop_id(&mut self, ty: &Type) -> Option<usize> {
        if let Some(id) = self.drop_ids.get(ty) {
            return *id;
        }
        let needs_drop = self.drop_hooks.contains_key(ty)
            || match ty {
                Type::Map { .. }
                | Type::Table(TableKind::Owned, _)
                | Type::Pool(PoolKind::Pool, _)
                | Type::Box(_)
                | Type::List(_)
                | Type::Deque(_)
                | Type::TaskHandle(_)
                | Type::Arena => true,
                Type::Sync(kind, _) => !matches!(kind, SyncKind::Atomic | SyncKind::Channel),
                Type::ArenaVal(elem) => self.drop_id(elem).is_some(),
                Type::Struct(id, _) => {
                    self.program
                        .gpu
                        .kind(ty)
                        .is_some_and(crate::checked::gpu::GpuType::owns_resource)
                        || self.program.structs[id.0]
                            .fields
                            .iter()
                            .any(|f| self.drop_id(&f.ty).is_some())
                }
                Type::Tuple(fields) => fields.iter().any(|ty| self.drop_id(ty).is_some()),
                Type::Array { elem, len } => {
                    len.array_length() != 0 && self.drop_id(elem).is_some()
                }
                Type::Enum(..) | Type::Option(_) | Type::Result { .. } => {
                    layout::variants(self.program, ty).iter().any(|&variant| {
                        layout::fields(self.program, ty, variant)
                            .iter()
                            .any(|ty| self.drop_id(ty).is_some())
                    })
                }
                _ => false,
            };
        let id = needs_drop.then(|| {
            let id = self.drop_worklist.len();
            self.drop_worklist.push(ty.clone());
            id
        });
        self.drop_ids.insert(ty.clone(), id);
        id
    }

    pub(super) fn emit_drop_glue(&mut self) {
        let mut id = 0;
        while let Some(ty) = self.drop_worklist.get(id).cloned() {
            let mut emit = Function::new(self, Type::Void);
            let arg = Value {
                name: "%arg0".into(),
                ir: "!llvm.ptr".into(),
            };
            if let Some(hook) = emit.module.drop_hooks.get(&ty) {
                emit.call(
                    &format!("vero_fn_{}", hook.0),
                    std::slice::from_ref(&arg),
                    UNIT,
                );
            }
            // The hook can replace its receiver, including changing an enum's tag.
            match &ty {
                Type::File | Type::FileLines | Type::Text | Type::TextBuilder => {} // Hook owns cleanup.
                Type::Map { key, value } => emit.drop_map(&arg, key, value),
                Type::Table(TableKind::Owned, row) => emit.drop_table(&arg, &ty, row),
                Type::Pool(PoolKind::Pool, elem) => emit.drop_pool(&arg, elem),
                Type::Arena => emit.drop_arena(&arg),
                Type::ArenaVal(elem) => emit.drop_arena_value(&arg, elem),
                Type::Box(elem) => emit.drop_box(&arg, elem),
                Type::List(elem) => emit.drop_list(&arg, elem),
                Type::Deque(elem) => emit.drop_deque(&arg, elem),
                Type::Sync(kind, elem) => emit.drop_sync(&arg, *kind, elem),
                Type::TaskHandle(_) => emit.drop_task(&arg),
                Type::Struct(..)
                    if emit
                        .module
                        .program
                        .gpu
                        .kind(&ty)
                        .is_some_and(crate::checked::gpu::GpuType::owns_resource) =>
                {
                    emit.drop_gpu(&arg, emit.module.program.gpu.kind(&ty).unwrap(), &ty);
                }
                Type::Struct(..) | Type::Tuple(_) => {
                    let count = match &ty {
                        Type::Struct(id, _) => emit.module.program.structs[id.0].fields.len(),
                        Type::Tuple(fields) => fields.len(),
                        _ => unreachable!(),
                    };
                    for i in (0..count).rev() {
                        emit.drop_field(&arg, &ty, i);
                    }
                }
                Type::Array { elem, len } if len.array_length() != 0 => {
                    let count = emit.int("i64", len.array_length());
                    let last = emit.int("i64", len.array_length() - 1);
                    emit.counted(&count, |this, index| {
                        let reverse = this.op("sub", &last, &index);
                        let ptr = this.element_ptr(&arg, &this.ty(elem), &reverse);
                        this.drop_ptr(&ptr, elem);
                    });
                }
                Type::Enum(..) | Type::Option(_) | Type::Result { .. } => {
                    let tag_ptr = emit.gep(&arg, &emit.ty(&ty), "0, 0", "");
                    let tag = emit.load(&tag_ptr, "i32");
                    let end = emit.label();
                    for variant in layout::variants(emit.module.program, &ty) {
                        let fields = layout::fields(emit.module.program, &ty, variant);
                        if !fields
                            .iter()
                            .any(|field| emit.module.drop_id(field).is_some())
                        {
                            continue;
                        }
                        let yes = emit.label();
                        let next = emit.label();
                        let expected = emit.int("i32", layout::tag(variant));
                        let matches = emit.icmp("eq", &tag, &expected);
                        emit.conditional(&matches, yes, next);
                        emit.begin(yes);
                        for (i, field) in fields.into_iter().enumerate().rev() {
                            if emit.module.drop_id(field).is_some() {
                                let ptr = emit.payload_field_ptr(&arg, &ty, variant, i);
                                emit.drop_ptr(&ptr, field);
                            }
                        }
                        emit.jump(end);
                        emit.begin(next);
                    }
                    emit.jump(end);
                    emit.begin(end);
                }
                _ => unreachable!("trivial type requested drop glue"),
            }
            let unit = emit.unit();
            emit.ret(&unit);
            emit.finish_abi(&format!("internal @vero_drop_{id}"), "%arg0: !llvm.ptr");
            id += 1;
        }
    }
}

impl Function<'_, '_> {
    pub(super) fn flag(&mut self) -> Value {
        let ptr = self.slot("i1");
        let zero = self.boolean(false);
        writeln!(
            self.prologue,
            "    llvm.store {}, {} : i1, !llvm.ptr",
            zero.name, ptr.name
        )
        .unwrap();
        ptr
    }

    fn set_flag(&mut self, flag: &Value, live: bool) {
        let live = self.boolean(live);
        self.store(flag, &live);
    }

    pub(super) fn allocate_drop_readiness(
        &mut self,
        ty: &Type,
        paths: Option<&BTreeSet<Vec<usize>>>,
    ) -> Option<DropReadiness> {
        let glue = self.module.drop_id(ty)?;
        let mut splits = BTreeSet::new();
        for path in paths.into_iter().flatten() {
            let mut target = ty;
            if path.iter().all(|&index| {
                if self.module.splittable_fields(target).is_none() {
                    return false;
                }
                target = layout::field(self.module.program, target, index);
                true
            }) && self.module.drop_id(target).is_some()
            {
                splits.extend((0..path.len()).map(|len| &path[..len]));
            }
        }
        if splits.is_empty() {
            Some(DropReadiness::Whole(LiveDrop {
                flag: self.flag(),
                glue,
            }))
        } else {
            let mut leaves = Vec::new();
            self.allocate_drop_fields(ty, &splits, &mut Vec::new(), &mut leaves);
            Some(DropReadiness::Fields(leaves))
        }
    }

    fn allocate_drop_fields(
        &mut self,
        ty: &Type,
        splits: &BTreeSet<&[usize]>,
        path: &mut Vec<usize>,
        leaves: &mut Vec<(Vec<usize>, LiveDrop)>,
    ) {
        let Some(glue) = self.module.drop_id(ty) else {
            return;
        };
        if splits.contains(path.as_slice()) {
            for index in (0..self.module.splittable_fields(ty).unwrap()).rev() {
                path.push(index);
                let field = layout::field(self.module.program, ty, index);
                self.allocate_drop_fields(field, splits, path, leaves);
                path.pop();
            }
        } else {
            leaves.push((
                path.clone(),
                LiveDrop {
                    flag: self.flag(),
                    glue,
                },
            ));
        }
    }

    pub(super) fn set_local_live(&mut self, local: LocalId, live: bool) {
        self.set_place_live(local, &[], live);
    }

    pub(super) fn set_place_live(&mut self, local: LocalId, path: &[usize], live: bool) {
        match self.frame.drop_readiness[local.0].clone() {
            Some(DropReadiness::Whole(state)) => {
                assert!(path.is_empty());
                self.set_flag(&state.flag, live);
            }
            Some(DropReadiness::Fields(leaves)) => {
                let mut matched = false;
                for (field, state) in leaves {
                    if field.starts_with(path) {
                        self.set_flag(&state.flag, live);
                        matched = true;
                    }
                }
                assert!(matched, "checked drop-readiness path must cover a leaf");
            }
            None => {}
        }
    }

    pub(super) fn move_place(&mut self, place: &CheckedPlace) {
        if place.projections.is_empty() {
            self.set_local_live(place.root, false);
        } else if let Some(path) = self.tracked_drop_path(place) {
            self.set_place_live(place.root, &path, false);
        }
    }

    // For operations that change readiness, not ordinary accesses to an
    // initialized subplace. Do not guess when a projection crosses an alias
    // boundary, a dynamic path, or an aggregate with indivisible cleanup.
    pub(super) fn tracked_drop_path(&mut self, place: &CheckedPlace) -> Option<Vec<usize>> {
        let local_ty = &self.frame.local_types[place.root.0].ty;
        let needs_drop = self.module.drop_id(&place.ty).is_some();
        let owned = self.frame.drop_readiness[place.root.0].is_some();
        if let Some(path) = self.module.static_drop_path(local_ty, &place.projections) {
            if owned && needs_drop {
                return Some(path);
            }
            if !needs_drop {
                return None;
            }
        }
        if needs_drop || self.module.drop_id(local_ty).is_some() {
            self.partial_drop_limit(place.span);
        }
        None
    }

    pub(super) fn drop_local(&mut self, local: LocalId) {
        let ptr = self.frame.locals[local.0].clone();
        let ty = &self.frame.local_types[local.0].ty;
        self.drop_live_place(local, &[], &ptr, ty);
    }

    pub(super) fn drop_live_place(
        &mut self,
        local: LocalId,
        path: &[usize],
        ptr: &Value,
        ty: &Type,
    ) {
        match self.frame.drop_readiness[local.0].clone() {
            Some(DropReadiness::Whole(state)) => {
                assert!(path.is_empty());
                self.drop_if_live(ptr, &state);
            }
            Some(DropReadiness::Fields(leaves)) => {
                let mut matched = false;
                for (field, state) in leaves {
                    if let Some(suffix) = field.strip_prefix(path) {
                        let mut ptr = ptr.clone();
                        let mut ty = ty;
                        for index in suffix {
                            ptr = self.field_ptr(&ptr, ty, *index);
                            ty = layout::field(self.module.program, ty, *index);
                        }
                        self.drop_if_live(&ptr, &state);
                        matched = true;
                    }
                }
                assert!(matched, "checked drop-readiness path must cover a leaf");
            }
            None => {}
        }
    }

    pub(super) fn drop_value(&mut self, value: &Value, ty: &Type) {
        if let Some(glue) = self.module.drop_id(ty) {
            let ptr = self.spill(value);
            self.call_glue(&ptr, glue);
        }
    }

    pub(super) fn drop_ptr(&mut self, ptr: &Value, ty: &Type) {
        if let Some(glue) = self.module.drop_id(ty) {
            self.call_glue(ptr, glue);
        }
    }

    fn call_glue(&mut self, ptr: &Value, glue: usize) {
        self.call(
            &format!("vero_drop_{glue}"),
            std::slice::from_ref(ptr),
            UNIT,
        );
    }

    pub(super) fn drop_field(&mut self, ptr: &Value, ty: &Type, index: usize) {
        let field = layout::field(self.module.program, ty, index);
        if self.module.drop_id(field).is_some() {
            let ptr = self.field_ptr(ptr, ty, index);
            self.drop_ptr(&ptr, field);
        }
    }

    pub(super) fn field_ptr(&mut self, ptr: &Value, ty: &Type, index: usize) -> Value {
        self.gep(ptr, &self.ty(ty), &format!("0, {index}"), "")
    }

    fn drop_if_live(&mut self, ptr: &Value, state: &LiveDrop) {
        let live = self.load(&state.flag, "i1");
        let yes = self.label();
        let done = self.label();
        self.conditional(&live, yes, done);
        self.begin(yes);
        self.set_flag(&state.flag, false);
        self.call_glue(ptr, state.glue);
        self.jump(done);
        self.begin(done);
    }

    pub(super) fn drop_temporaries(&mut self, depth: usize) {
        self.drop_temporary_range(depth..self.frame.temporaries.len());
    }

    pub(super) fn drop_temporary_range(&mut self, range: std::ops::Range<usize>) {
        for i in range.rev() {
            let temp = self.frame.temporaries[i].clone();
            self.drop_if_live(&temp.ptr, &temp.state);
        }
    }

    pub(super) fn drop_abandoned_temporaries(&mut self, depth: usize) {
        for i in (depth..self.frame.temporaries.len()).rev() {
            // A guard's defers still have read access to its pattern bindings,
            // and an active accessor activation still reads its argument
            // temporaries until ResumeAccessor finishes.
            let protected = self
                .frame
                .guard_inputs
                .values()
                .any(|range| range.contains(&i))
                || self
                    .frame
                    .projections
                    .iter()
                    .any(|projection| projection.arg_temporaries.contains(&i));
            if !protected {
                let temp = self.frame.temporaries[i].clone();
                self.drop_if_live(&temp.ptr, &temp.state);
            }
        }
    }

    pub(super) fn own_temporary(&mut self, ptr: &Value, ty: &Type) -> Option<usize> {
        let glue = self.module.drop_id(ty)?;
        let flag = self.flag();
        self.set_flag(&flag, true);
        let index = self.frame.temporaries.len();
        self.frame.temporaries.push(Temporary {
            ptr: ptr.clone(),
            state: LiveDrop { flag, glue },
        });
        Some(index)
    }

    pub(super) fn prepare_owner(&mut self, value: &Value, ty: &Type) -> Option<usize> {
        self.module.drop_id(ty)?;
        let ptr = self.spill(value);
        self.own_temporary(&ptr, ty)
    }

    pub(super) fn relinquish(&mut self, index: Option<usize>) {
        if let Some(index) = index {
            let flag = self.frame.temporaries[index].state.flag.clone();
            self.set_flag(&flag, false);
        }
    }

    pub(super) fn partial_drop_limit(&mut self, span: Span) {
        self.module.lowering_error.get_or_insert_with(|| {
            Diagnostic::new(
                "V0610",
                DiagClass::ImplementationLimit,
                "native partial drop readiness requires an owned struct or tuple field path without indirection or custom Drop ancestors",
            )
            .at(span)
        });
    }

    pub(super) fn finish_pattern(&mut self, pattern: &CheckedPattern, owner: Option<&Value>) {
        if let CheckedPatternKind::Bind(local) = pattern.kind {
            if owner.is_some() {
                self.set_local_live(local, true);
            }
            return;
        }
        if let Some(ptr) = owner
            && self.module.drop_hooks.contains_key(&pattern.ty)
        {
            // The checker allows only Copy bindings when destructuring a custom-Drop value.
            self.drop_ptr(ptr, &pattern.ty);
            return;
        }
        match &pattern.kind {
            CheckedPatternKind::Wildcard
            | CheckedPatternKind::Literal(_)
            | CheckedPatternKind::IntegerRange(..) => {
                if let Some(ptr) = owner {
                    self.drop_ptr(ptr, &pattern.ty);
                }
            }
            CheckedPatternKind::Tuple(fields) => {
                self.finish_pattern_fields(pattern, owner, None, fields.len(), |i| fields.get(i));
            }
            CheckedPatternKind::Record(id, fields) => {
                let count = self.module.program.structs[id.0].fields.len();
                self.finish_pattern_fields(pattern, owner, None, count, |i| {
                    fields.iter().find(|(index, _)| *index == i).map(|(_, p)| p)
                });
            }
            CheckedPatternKind::Variant(variant, fields) => {
                let count = layout::fields(self.module.program, &pattern.ty, *variant).len();
                self.finish_pattern_fields(pattern, owner, Some(*variant), count, |i| {
                    fields.iter().find(|(index, _)| *index == i).map(|(_, p)| p)
                });
            }
            CheckedPatternKind::Bind(_) => unreachable!(),
        }
    }

    fn finish_pattern_fields<'a>(
        &mut self,
        pattern: &CheckedPattern,
        ptr: Option<&Value>,
        variant: Option<super::VariantId>,
        count: usize,
        child: impl Fn(usize) -> Option<&'a CheckedPattern>,
    ) {
        for i in (0..count).rev() {
            let ty = if let Some(variant) = variant {
                layout::fields(self.module.program, &pattern.ty, variant)[i]
            } else {
                layout::field(self.module.program, &pattern.ty, i)
            };
            let field = ptr
                .filter(|_| self.module.drop_id(ty).is_some())
                .map(|ptr| {
                    if let Some(variant) = variant {
                        self.payload_field_ptr(ptr, &pattern.ty, variant, i)
                    } else {
                        self.gep(ptr, &self.ty(&pattern.ty), &format!("0, {i}"), "")
                    }
                });
            if let Some(child) = child(i) {
                self.finish_pattern(child, field.as_ref());
            } else if let Some(field) = field {
                self.drop_ptr(&field, ty);
            }
        }
    }
}

pub(super) fn owns_value(expr: &CheckedExpr) -> bool {
    match expr.kind {
        CheckedExprKind::Place(_) | CheckedExprKind::Project(..) => {
            expr.acquisition == Some(crate::checked::Acquisition::Move)
        }
        _ => true,
    }
}
