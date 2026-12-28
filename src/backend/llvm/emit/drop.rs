use super::*;
use crate::checked::{ParamIntent, PoolKind, SyncKind, TableKind};
use crate::lower::DropBody;
use crate::mir::BodyOwner;
use std::collections::BTreeSet;

#[derive(Clone)]
pub(super) struct Leaf {
    path: Vec<usize>,
    addr: LlvmVal,
    flag: LlvmVal,
    glue: String,
}

fn unsupported(ty: &Type) -> Diagnostic {
    Diagnostic::invalid(
        "V0900",
        format!("unsupported direct LLVM destruction for {ty:?}"),
    )
}

impl ModuleEmitter<'_> {
    // The same ptr -> void ABI serves lexical cleanup, nested fields and scheduler callbacks.
    pub(super) fn glue(&mut self, ty: &Type) -> Result<Option<String>> {
        if let Some(glue) = self.glues.get(ty) {
            return Ok(glue.clone());
        }
        let name = format!("vero_drop_{}", self.glues.len());
        self.glues.insert(ty.clone(), None);
        let mut f = LlvmFunction::new(
            "internal ",
            &name,
            LlvmType::Void,
            vec![LlvmParam {
                name: "%owner".into(),
                ty: LlvmType::Ptr,
                noalias: false,
            }],
        );
        let ptr = LlvmVal::local(LlvmType::Ptr, "%owner");
        let entry = f.add_block("entry");
        let mut end = entry;
        let hook = self.native.drop_hooks.get(ty);
        let mut needed = hook.is_some();
        if let Some(id) = hook {
            f.call(
                entry,
                &format!("@vero_fn_{}", id.0),
                std::slice::from_ref(&ptr),
                LlvmType::Void,
            );
        }
        let program = self.program;
        if let Some(kind) = program.gpu.kind(ty).filter(|k| k.owns_resource()) {
            let tag = match kind {
                GpuType::Device => 0,
                GpuType::Buffer => 1,
                GpuType::Completion => 2,
                _ => return Err(unsupported(ty)),
            };
            self.llvm.declare(
                "__vero_gpu_drop",
                LlvmType::Void,
                vec![LlvmType::Ptr, LlvmType::I32],
                "",
            );
            let handle = f.load(entry, &ptr, LlvmType::Ptr);
            f.call(
                entry,
                "@__vero_gpu_drop",
                &[handle, LlvmVal::int(32, tag)],
                LlvmType::Void,
            );
            needed = true;
        } else {
            match ty {
                Type::TaskHandle(_) => {
                    self.llvm
                        .declare("__vero_task_drop", LlvmType::Void, vec![LlvmType::Ptr], "");
                    let handle = f.load(entry, &ptr, LlvmType::Ptr);
                    f.call(entry, "@__vero_task_drop", &[handle], LlvmType::Void);
                    needed = true;
                }
                Type::Struct(..) | Type::Tuple(_) => {
                    let layout = layout_of(program, ty).ty;
                    let LlvmType::Struct(fields) = &layout else {
                        return Err(unsupported(ty));
                    };
                    for i in (0..fields.len()).rev() {
                        if let Some(glue) = self.glue(&field_type(program, ty, i))? {
                            let field = f.gep_struct_field(entry, &layout, &ptr, i);
                            f.call(entry, &format!("@{glue}"), &[field], LlvmType::Void);
                            needed = true;
                        }
                    }
                }
                Type::Array { elem, len } if len.array_length() != 0 => {
                    if let Some(glue) = self.glue(elem)? {
                        let body = f.add_block("reverse");
                        end = f.add_block("done");
                        f.br(entry, "reverse");
                        let counter = LlvmVal::local(LlvmType::I64, "%count");
                        let idx = f.binop(body, "sub", &counter, &LlvmVal::int(64, 1));
                        f.blocks[body].phis.push(LlvmPhi {
                            result: counter.repr,
                            ty: LlvmType::I64,
                            incoming: vec![
                                (len.array_length().to_string(), "entry".into()),
                                (idx.repr.clone(), "reverse".into()),
                            ],
                        });
                        let field = f.gep_elem(body, &layout_of(program, elem).ty, &ptr, &idx);
                        f.call(body, &format!("@{glue}"), &[field], LlvmType::Void);
                        let done = f.icmp(body, "eq", &idx, &LlvmVal::int(64, 0));
                        f.cond_br(body, &done, "done", "reverse");
                        needed = true;
                    }
                }
                Type::Option(_) | Type::Result { .. } | Type::Enum(..) => {
                    // A user hook can change the active variant. Inspect the tag afterwards.
                    let mut cases = Vec::new();
                    end = f.add_block("done");
                    for variant in super::super::layout::variants(program, ty) {
                        let fields = variant_fields(program, ty, variant);
                        let mut block = None;
                        for (i, field) in fields.iter().enumerate().rev() {
                            if let Some(glue) = self.glue(field)? {
                                let bb = *block.get_or_insert_with(|| f.add_fresh_block("variant"));
                                let addr = payload_ptr(program, &mut f, bb, &ptr, ty, variant, i);
                                f.call(bb, &format!("@{glue}"), &[addr], LlvmType::Void);
                                needed = true;
                            }
                        }
                        if let Some(bb) = block {
                            f.br(bb, "done");
                            cases.push((variant_tag(variant), f.blocks[bb].label.clone()));
                        }
                    }
                    let tag = f.load(entry, &ptr, LlvmType::I32);
                    f.switch_i32(entry, &tag, "done", &cases);
                }
                Type::File | Type::FileLines | Type::Text | Type::TextBuilder if !needed => {
                    return Err(unsupported(ty));
                }
                Type::Map { .. }
                | Type::Table(TableKind::Owned, _)
                | Type::Pool(PoolKind::Pool, _)
                | Type::Box(_)
                | Type::List(_)
                | Type::Deque(_)
                | Type::Arena => return Err(unsupported(ty)),
                Type::Sync(kind, _) if !matches!(kind, SyncKind::Atomic | SyncKind::Channel) => {
                    return Err(unsupported(ty));
                }
                Type::ArenaVal(elem) if self.glue(elem)?.is_some() => return Err(unsupported(ty)),
                _ => {}
            }
        }
        if !needed {
            return Ok(None);
        }
        f.ret(end, None);
        self.llvm.push_function(f);
        self.glues.insert(ty.clone(), Some(name.clone()));
        Ok(Some(name))
    }

    pub(super) fn drop_ptr(
        &mut self,
        f: &mut LlvmFunction,
        bb: usize,
        ptr: &LlvmVal,
        ty: &Type,
    ) -> Result<()> {
        if let Some(glue) = self.glue(ty)? {
            f.call(
                bb,
                &format!("@{glue}"),
                std::slice::from_ref(ptr),
                LlvmType::Void,
            );
        }
        Ok(())
    }
}

impl FnEmitter<'_, '_> {
    pub(super) fn init_readiness(&mut self) -> Result<()> {
        let body = self.body;
        let owner = match body.owner {
            BodyOwner::Function { id, .. } => DropBody::Function(id),
            BodyOwner::Test { index, .. } => DropBody::Test(index),
        };
        let native = self.module.native;
        // Only the owner's locals share its checked-local namespace. Provider
        // locals are remapped during inlining, so use their MIR paths directly.
        let owner_count = match owner {
            DropBody::Function(f) => native.checked.functions[f.0].locals.len(),
            DropBody::Test(i) => native.checked.tests[i].locals.len(),
        };
        let mut paths = BTreeMap::<LocalId, BTreeSet<Vec<usize>>>::new();
        if let Some(checked) = native.drop_paths.get(&owner) {
            for (id, local) in body.locals.iter_enumerated().take(owner_count) {
                if let Some(fields) = local.checked_local.and_then(|l| checked.get(&l)) {
                    paths.insert(id, fields.clone());
                }
            }
        }
        let moves = body
            .semantics
            .accesses
            .iter()
            .filter(|a| a.acquisition == Acquisition::Move)
            .map(|a| a.place);
        let initializations = body.semantics.stores.iter().filter_map(|s| match s.target {
            crate::mir::StoreTarget::Place(id) if s.partial_init => Some(id),
            _ => None,
        });
        for place in moves.chain(initializations).map(|id| &body.places[id]) {
            if place.root.index() >= owner_count
                && !place.projections.is_empty()
                && let Some(path) = place
                    .projections
                    .iter()
                    .map(|p| match p {
                        PlaceProjection::Field(i) => Some(*i),
                        _ => None,
                    })
                    .collect::<Option<Vec<_>>>()
            {
                paths.entry(place.root).or_default().insert(path);
            }
        }
        for (id, local) in body.locals.iter_enumerated() {
            let param = matches!(local.kind, LocalKind::Param { .. });
            if let LocalKind::Param { intent, .. } = local.kind {
                let once = matches!(owner, DropBody::Function(f) if local.checked_local.is_some_and(|l| native.checked.functions[f.0].once_captures.contains(&l)));
                if intent != ParamIntent::Take && !once {
                    continue;
                }
            }
            let ptr = match &self.local_slots[id.index()] {
                LocalStorage::Slot(p) | LocalStorage::DirectPtr(p) => p.clone(),
                LocalStorage::ZeroSized => LlvmVal::null_ptr(),
                LocalStorage::IndirectPtrSlot(_) => continue,
            };
            if self.module.glue(&local.ty)?.is_none() {
                continue;
            }
            let mut splits = BTreeSet::new();
            for path in paths.get(&id).into_iter().flatten() {
                let mut ty = local.ty.clone();
                if path.iter().all(|&i| {
                    if !self.splittable(&ty) {
                        return false;
                    }
                    ty = field_type(self.module.program, &ty, i);
                    true
                }) && self.module.glue(&ty)?.is_some()
                {
                    splits.extend((0..path.len()).map(|n| path[..n].to_vec()));
                }
            }
            self.allocate_leaves(id, &local.ty, ptr, &splits, Vec::new(), param)?;
        }
        Ok(())
    }

    fn splittable(&self, ty: &Type) -> bool {
        matches!(ty, Type::Tuple(_) | Type::Struct(..))
            && !self.module.native.drop_hooks.contains_key(ty)
            && !self
                .module
                .program
                .gpu
                .kind(ty)
                .is_some_and(GpuType::owns_resource)
    }

    fn allocate_leaves(
        &mut self,
        id: LocalId,
        ty: &Type,
        ptr: LlvmVal,
        splits: &BTreeSet<Vec<usize>>,
        path: Vec<usize>,
        live: bool,
    ) -> Result<()> {
        let Some(glue) = self.module.glue(ty)? else {
            return Ok(());
        };
        if splits.contains(&path) {
            let layout = layout_of(self.module.program, ty).ty;
            let LlvmType::Struct(fields) = &layout else {
                return Err(unsupported(ty));
            };
            for i in (0..fields.len()).rev() {
                let mut child = path.clone();
                child.push(i);
                let addr = self.func.gep_struct_field(0, &layout, &ptr, i);
                self.allocate_leaves(
                    id,
                    &field_type(self.module.program, ty, i),
                    addr,
                    splits,
                    child,
                    live,
                )?;
            }
        } else {
            let flag = self.func.alloca(&LlvmType::I1);
            self.func.store(0, &LlvmVal::bool(live), &flag);
            self.leaves.entry(id).or_default().push(Leaf {
                path,
                addr: ptr,
                flag,
                glue,
            });
        }
        Ok(())
    }

    fn tracked(&mut self, id: PlaceId) -> Result<Vec<Leaf>> {
        let p = &self.body.places[id];
        if self.module.glue(&p.ty)?.is_none() {
            return Ok(vec![]);
        }
        let Some(leaves) = self.leaves.get(&p.root) else {
            return Ok(vec![]);
        };
        Ok(leaves
            .iter()
            .filter(|leaf| {
                p.projections.len() <= leaf.path.len()
                    && p.projections
                        .iter()
                        .zip(&leaf.path)
                        .all(|(proj, i)| matches!(proj,PlaceProjection::Field(j) if i==j))
            })
            .cloned()
            .collect())
    }

    pub(super) fn move_out(&mut self, bb: usize, id: PlaceId) -> Result<()> {
        let leaves = self.tracked(id)?;
        let ty = &self.body.places[id].ty;
        if leaves.is_empty() && self.module.glue(ty)?.is_some() {
            return Err(unsupported(ty));
        }
        for leaf in leaves {
            self.func.store(bb, &LlvmVal::bool(false), &leaf.flag);
        }
        Ok(())
    }

    pub(super) fn destroy_live(&mut self, cur: &mut usize, leaves: &[Leaf]) {
        for leaf in leaves {
            let live = self.func.load(*cur, &leaf.flag, LlvmType::I1);
            let drop = self.func.add_fresh_block("drop");
            let next = self.func.add_fresh_block("after_drop");
            let next_label = self.func.blocks[next].label.clone();
            self.func.cond_br(
                *cur,
                &live,
                &self.func.blocks[drop].label.clone(),
                &next_label,
            );
            self.func.store(drop, &LlvmVal::bool(false), &leaf.flag);
            self.func.call(
                drop,
                &format!("@{}", leaf.glue),
                std::slice::from_ref(&leaf.addr),
                LlvmType::Void,
            );
            self.func.br(drop, &next_label);
            *cur = next;
        }
    }

    pub(super) fn store_owned(
        &mut self,
        cur: &mut usize,
        plan: &crate::mir::StorePlan,
        ptr: &LlvmVal,
        ty: &Type,
        rhs: &LlvmVal,
    ) -> Result<()> {
        let leaves = match plan.target {
            crate::mir::StoreTarget::Place(p) => self.tracked(p)?,
            _ => vec![],
        };
        if !plan.partial_init {
            if leaves.is_empty() {
                self.module.drop_ptr(&mut self.func, *cur, ptr, ty)?;
            } else {
                self.destroy_live(cur, &leaves);
            }
        } else if leaves.is_empty() && self.module.glue(ty)?.is_some() {
            return Err(unsupported(ty));
        }
        if rhs.ty.has_abi_slot() {
            self.func.store(*cur, rhs, ptr);
        }
        for leaf in leaves {
            self.func.store(*cur, &LlvmVal::bool(true), &leaf.flag);
        }
        Ok(())
    }

    pub(super) fn drop_value(&mut self, bb: usize, id: ValueId) -> Result<()> {
        let ty = self.mir_val_ty(id).clone();
        let value = self.val(id);
        let ptr = self.spill(bb, &value);
        self.module.drop_ptr(&mut self.func, bb, &ptr, &ty)
    }
}
