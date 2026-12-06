//! Drop glue for concrete storage. Local and temporary flags record ownership,
//! not bits in the value's representation.

use super::{Function, Module, PoolKind, Span, Type, UNIT, Value, layout};
use crate::checked::{
    CheckedExpr, CheckedExprKind, CheckedPattern, CheckedPatternKind, LocalId, SyncKind, TableKind,
};
use crate::diag::{DiagClass, Diagnostic};
use std::fmt::Write;

#[derive(Clone)]
pub(super) struct Temporary {
    ptr: Value,
    flag: Value,
    glue: usize,
}

impl Module<'_> {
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
        let zero = self.name();
        writeln!(self.prologue, "    {zero} = llvm.mlir.constant(0 : i1) : i1\n    llvm.store {zero}, {} : i1, !llvm.ptr", ptr.name).unwrap();
        ptr
    }

    fn set_flag(&mut self, flag: &Value, live: bool) {
        let live = self.boolean(live);
        self.store(flag, &live);
    }

    pub(super) fn set_local_live(&mut self, local: LocalId, live: bool) {
        if let Some(flag) = self.frame.live_flags[local.0].clone() {
            self.set_flag(&flag, live);
        }
    }

    pub(super) fn drop_local(&mut self, local: LocalId) {
        if let Some(flag) = self.frame.live_flags[local.0].clone() {
            let ptr = self.frame.locals[local.0].clone();
            let glue = self
                .module
                .drop_id(&self.frame.local_types[local.0].ty)
                .unwrap();
            self.drop_if_live(&Temporary { ptr, flag, glue });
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
            let ptr = self.gep(ptr, &self.ty(ty), &format!("0, {index}"), "");
            self.drop_ptr(&ptr, field);
        }
    }

    fn drop_if_live(&mut self, temp: &Temporary) {
        let live = self.load(&temp.flag, "i1");
        let yes = self.label();
        let done = self.label();
        self.conditional(&live, yes, done);
        self.begin(yes);
        self.set_flag(&temp.flag, false);
        self.call_glue(&temp.ptr, temp.glue);
        self.jump(done);
        self.begin(done);
    }

    pub(super) fn drop_temporaries(&mut self, depth: usize) {
        self.drop_temporary_range(depth..self.frame.temporaries.len());
    }

    pub(super) fn drop_temporary_range(&mut self, range: std::ops::Range<usize>) {
        for i in range.rev() {
            let temp = self.frame.temporaries[i].clone();
            self.drop_if_live(&temp);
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
                self.drop_if_live(&temp);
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
            flag,
            glue,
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
            let flag = self.frame.temporaries[index].flag.clone();
            self.set_flag(&flag, false);
        }
    }

    pub(super) fn partial_drop_limit(&mut self, span: Span) {
        self.module.lowering_error.get_or_insert_with(|| {
            Diagnostic::new(
                "V0610",
                DiagClass::ImplementationLimit,
                "native partial moves from a place needing drop require field-level drop flags",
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
