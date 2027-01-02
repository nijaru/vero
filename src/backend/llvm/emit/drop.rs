use super::*;
use crate::checked::{ParamIntent, PoolKind, SyncKind, TableKind};
use crate::mir::BodyOwner;
use std::collections::BTreeSet;

#[derive(Default)]
struct Readiness {
    splits: BTreeSet<Vec<usize>>,
    shared: BTreeSet<Vec<usize>>,
    incoming: Option<LlvmVal>,
    live: bool,
}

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
        if let Some(owner) = &mut self.glue_unit {
            let glue = owner.glue(ty)?;
            if let Some(name) = &glue {
                self.llvm
                    .declare(name, LlvmType::Void, vec![LlvmType::Ptr], "");
            }
            return Ok(glue);
        }
        if let Some(glue) = self.glues.get(ty) {
            return Ok(glue.clone());
        }
        let name = if self.symbols.is_some() {
            format!(
                "vero_drop_{}",
                crate::util::sha256_hex16(format!("{ty:?}").as_bytes())
            )
        } else {
            format!("vero_drop_{}", self.glues.len())
        };
        // Recursive payloads may refer to this glue through an owning pointer.
        self.glues.insert(ty.clone(), Some(name.clone()));
        let mut f = self.llvm.function(
            if self.symbols.is_some() {
                ""
            } else {
                "internal "
            },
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
                &self.symbol(id.0),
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
                _ if ty.is_erased_box()
                    || matches!(ty, Type::ScopedCallback(sig) if sig.mode == crate::checked::CallableMode::Once) =>
                {
                    let fat = f.load(entry, &ptr, layout_of(program, ty).ty);
                    let (data, target) = super::erasure::slot(&mut f, entry, &fat, 0);
                    f.call(entry, &target.repr, &[data], LlvmType::Void);
                    needed = true;
                }
                Type::Box(elem) => {
                    let data = f.load(entry, &ptr, LlvmType::Ptr);
                    self.drop_ptr(&mut f, entry, &data, elem)?;
                    self.free_box(&mut f, entry, &data, elem);
                    needed = true;
                }
                Type::Arena => {
                    let header = f.load(entry, &ptr, LlvmType::Ptr);
                    self.llvm
                        .declare("__vero_arena_free", LlvmType::Void, vec![LlvmType::Ptr], "");
                    f.call(entry, "@__vero_arena_free", &[header], LlvmType::Void);
                    needed = true;
                }
                Type::List(elem) | Type::Deque(elem) => {
                    let value = f.load(entry, &ptr, layout_of(program, ty).ty);
                    let buffer =
                        super::buffer::Buffer::new(&mut f, entry, &value, layout_of(program, elem));
                    if let Some(glue) = self.glue(elem)? {
                        buffer.drop_suffix(&mut f, &mut end, &LlvmVal::int(64, 0), &glue);
                    }
                    buffer.free(self, &mut f, end);
                    needed = true;
                }
                Type::Table(TableKind::Owned, _) => {
                    let v = f.load(entry, &ptr, layout_of(program, ty).ty);
                    let table = super::table::Table::load(program, &mut f, entry, ty, &v);
                    table.destroy(self, &mut f, &mut end, true)?;
                    needed = true;
                }
                Type::Map { .. } | Type::Pool(PoolKind::Pool, _) => {
                    self.drop_collection(&mut f, &mut end, &ptr, ty)?;
                    needed = true;
                }
                Type::Sync(kind, elem) if !matches!(kind, SyncKind::Atomic | SyncKind::Channel) => {
                    let mut host = super::runtime::Host {
                        module: self,
                        f: &mut f,
                        bb: end,
                        error: None,
                    };
                    host.drop_sync(&ptr, *kind, elem);
                    if let Some(e) = host.error {
                        return Err(e);
                    }
                    end = host.bb;
                    needed = true;
                }
                Type::ArenaVal(elem) if self.glue(elem)?.is_some() => {
                    let data = f.load(entry, &ptr, LlvmType::Ptr);
                    self.drop_ptr(&mut f, entry, &data, elem)?;
                    needed = true;
                }
                _ => {}
            }
        }
        if !needed {
            self.glues.insert(ty.clone(), None);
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
        let mut paths = BTreeMap::<LocalId, BTreeSet<Vec<usize>>>::new();
        let mut shared = BTreeMap::<LocalId, BTreeSet<Vec<usize>>>::new();
        for cap in body
            .semantics
            .environments
            .iter()
            .flat_map(|e| &e.captures)
            .filter(|c| c.share_readiness)
        {
            let p = body
                .operand_place(cap.value)
                .expect("owner capture address");
            let path: Vec<_> = p
                .projections
                .iter()
                .map(|p| match p {
                    PlaceProjection::Field(i) => *i,
                    _ => unreachable!("owner capture must have a stable address"),
                })
                .collect();
            paths.entry(p.root).or_default().insert(path.clone());
            shared.entry(p.root).or_default().insert(path);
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
            if !place.projections.is_empty()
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
            let mut plan = Readiness {
                live: param,
                shared: shared.remove(&id).unwrap_or_default(),
                ..Default::default()
            };
            if let LocalKind::Param { intent, .. } = local.kind {
                let function = match body.owner {
                    BodyOwner::Function { id, .. } => &self.module.program.functions[id.0],
                    _ => unreachable!("parameter outside function"),
                };
                let owner = function.closure.as_ref().is_some_and(|ctx| {
                    local
                        .checked_local
                        .is_some_and(|l| ctx.owner_captures.contains(&l))
                });
                if owner {
                    let LocalStorage::DirectPtr(packet) = &mut self.local_slots[id.index()] else {
                        unreachable!("visitor borrows owner storage")
                    };
                    plan.incoming = Some(packet.clone());
                    *packet = self.func.load(0, packet, LlvmType::Ptr);
                    plan.shared.insert(Vec::new());
                } else if intent != ParamIntent::Take
                    && !local
                        .checked_local
                        .is_some_and(|l| function.once_captures.contains(&l))
                {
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
                    plan.splits
                        .extend((0..path.len()).map(|n| path[..n].to_vec()));
                }
            }
            self.allocate_leaves(id, &local.ty, ptr, &plan, Vec::new())?;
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
        plan: &Readiness,
        path: Vec<usize>,
    ) -> Result<()> {
        let Some(glue) = self.module.glue(ty)? else {
            return Ok(());
        };
        // Both sides enumerate the same destructible leaves in drop order,
        // regardless of which fields the other body happens to move.
        if plan.splits.contains(&path)
            || (self.splittable(ty) && plan.shared.iter().any(|p| path.starts_with(p)))
        {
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
                    plan,
                    child,
                )?;
            }
        } else {
            let flag = if let Some(packet) = &plan.incoming {
                let i = self.leaves.get(&id).map_or(0, Vec::len) + 1;
                let slot =
                    self.func
                        .gep_elem(0, &LlvmType::Ptr, packet, &LlvmVal::int(64, i as i128));
                self.func.load(0, &slot, LlvmType::Ptr)
            } else {
                let flag = self.func.alloca(&LlvmType::I1);
                self.func.store(0, &LlvmVal::bool(plan.live), &flag);
                flag
            };
            self.leaves.entry(id).or_default().push(Leaf {
                path,
                addr: ptr,
                flag,
                glue,
            });
        }
        Ok(())
    }

    // A synchronous visitor gets the address followed by pointers to the
    // enclosing frame's flags. Nested visitors forward those same flags.
    pub(super) fn owner_address(
        &mut self,
        bb: usize,
        id: PlaceId,
        addr: LlvmVal,
    ) -> Result<LlvmVal> {
        let leaves = self.tracked(id)?;
        let packet = self.func.alloca(&LlvmType::Array(
            leaves.len() as u64 + 1,
            Box::new(LlvmType::Ptr),
        ));
        self.func.store(bb, &addr, &packet);
        for (i, leaf) in leaves.iter().enumerate() {
            let slot = self.func.gep_elem(
                bb,
                &LlvmType::Ptr,
                &packet,
                &LlvmVal::int(64, (i + 1) as i128),
            );
            self.func.store(bb, &leaf.flag, &slot);
        }
        Ok(packet)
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
        // A field may be moved on only one predecessor. Readiness, not
        // the syntactic initialization classification, decides at the join.
        if !leaves.is_empty() {
            self.destroy_live(cur, &leaves);
        } else if !plan.partial_init {
            self.module.drop_ptr(&mut self.func, *cur, ptr, ty)?;
        } else if self.module.glue(ty)?.is_some() {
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
