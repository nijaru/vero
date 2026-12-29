use super::*;
impl Instance<'_, '_> {
    pub(super) fn terminator(&mut self, mut t: Terminator) -> Result<Terminator> {
        use Terminator::*;
        let s = &self.cx.input.semantics;
        if let ComptimeBranch(id) = t {
            let p = &s.comptime_branches[id];
            let take = match &p.predicate {
                MirComptimePredicate::Target(b) => *b,
                MirComptimePredicate::Capability(ty, w) => {
                    let empty = GenericParams::default();
                    let w = w.substitute_and_normalize(self.spec.src, &empty, &self.cx.frame.subst);
                    self.concrete(ty)
                        .implements_trait(self.spec.src, &empty, &w)
                }
                MirComptimePredicate::Scalar(e) => matches!(self.scalar(e)?, Constant::Bool(true)),
            };
            t = Goto(if take { p.yes.clone() } else { p.no.clone() });
        }
        match &mut t {
            Goto(e) => self.edge(e),
            Branch { condition, yes, no } => {
                *condition = self.val(*condition);
                self.edge(no);
                self.edge(yes)
            }
            SwitchVariant {
                value,
                arms,
                default,
            } => {
                *value = self.val(*value);
                if let Some(e) = default {
                    self.edge(e)
                }
                for a in arms {
                    Self::variant(
                        &mut a.variant,
                        self.out.values[*value].ty.as_value().unwrap(),
                    );
                    self.edge(&mut a.edge)
                }
            }
            Checked {
                operation,
                success,
                trap,
            } => {
                let mut op = s.checked_ops[*operation].clone();
                op.origin = self.cx.origin(op.origin);
                for v in &mut op.operands {
                    *v = self.val(*v)
                }
                *operation = self.out.semantics.checked_ops.push(op);
                self.edge(trap);
                self.edge(success)
            }
            OpenAccessor(id) => *id = self.inline_accessor(*id)?,
            Yield { address, resume } => return self.suspend(*address, resume.target),
            Complete { pending, result } => {
                let mut args = self
                    .optional(Some(*pending))
                    .into_iter()
                    .collect::<Vec<_>>();
                args.extend(result.map(|v| self.val(v)));
                let finish = self.cx.inline.as_ref().unwrap().finish.unwrap_or_else(|| {
                    let end = self.fresh();
                    self.cx.inline.as_mut().unwrap().finish = Some(end);
                    end
                });
                return Ok(Goto(Edge::with_args(finish, args)));
            }
            AccessorYield(_) => unreachable!("already specialized"),
            Resume(id) => {
                let mut p = s.resumes[*id].clone();
                p.activation = self.cx.frame.opens[&p.activation];
                p.pending = self.optional(p.pending);
                self.resumed.insert(p.activation);
                p.site_tag = None;
                p.targets = Box::new([]);
                *id = self.out.semantics.resumes.push(p)
            }
            DispatchPending(id) => {
                let mut p = s.dispatches[*id].clone();
                p.spec = self.pending(p.spec);
                p.pending = self.optional(p.pending);
                for arm in &mut p.arms {
                    self.edge(&mut arm.edge)
                }
                *id = self.out.semantics.dispatches.push(p)
            }
            Return(v) => *v = v.map(|v| self.val(v)),
            Trap(id) => *id = self.cx.trap(*id),
            Unreachable => (),
            ComptimeBranch(_) => unreachable!(),
        }
        Ok(t)
    }
    pub(super) fn finish_sites(&mut self) {
        let mut tags = BTreeMap::new();
        for (id, open) in self.out.semantics.opens.iter_mut().enumerate() {
            open.yield_site_count = self
                .sites
                .get(&OpenId::new(id))
                .map_or(0, |v| v.len() as u32);
        }
        for (activation, sites) in &self.sites {
            if sites.len() < 2 {
                continue;
            }
            for (index, &(block, _)) in sites.iter().enumerate() {
                let Terminator::AccessorYield(id) = self.out.blocks[block].terminator else {
                    unreachable!()
                };
                let inst = self.out.next_inst_id();
                let y = &mut self.out.semantics.yields[id];
                let caller = y.caller_body.target;
                let origin = self.out.values[y.address].origin;
                let ty = MirTy::SiteTag(*activation);
                if index == 0 {
                    let params = &mut self.out.blocks[caller].params;
                    let tag = self.out.values.push(ValueDef {
                        origin,
                        ty: ty.clone(),
                        kind: ValueKind::BlockParam {
                            block: caller,
                            index: params.len() as u32,
                        },
                    });
                    params.push(tag);
                    tags.insert(*activation, tag);
                }
                let tag = self.out.values.push(ValueDef {
                    origin,
                    ty,
                    kind: ValueKind::Inst { block, inst },
                });
                let c = self.out.semantics.constants.push(MirConstant {
                    ty: Type::Int,
                    value: MirConstantValue::Int(index as i128),
                });
                self.out.blocks[block].instructions.push(Inst {
                    id: inst,
                    kind: InstKind::Constant(c),
                    result: Some(tag),
                    origin,
                });
                y.caller_body = Edge::with_args(caller, [y.address, tag]);
            }
        }
        for r in self.out.semantics.resumes.iter_mut() {
            r.site_tag = tags.get(&r.activation).copied();
            r.targets = self.sites[&r.activation]
                .iter()
                .enumerate()
                .map(|(i, &(_, target))| ResumeTarget {
                    site_index: i as u32,
                    edge: Edge::with_args(
                        target.unwrap(),
                        r.pending.into_iter().collect::<Vec<_>>(),
                    ),
                })
                .collect();
        }
        if tags.len() > 1 {
            self.spill_suspended_tags();
        }
    }

    // A different site of an enclosing provider can enter the shared caller
    // without passing through this activation. Its resume switch therefore
    // breaks SSA dominance even though only the matching site can return here.
    fn spill_suspended_tags(&mut self) {
        let dom = crate::mir::verify::Dominators::compute(&self.out);
        let mut slots = BTreeMap::new();
        for n in 0..self.out.blocks.len() {
            let block = BlockId::new(n);
            let Terminator::Resume(id) = self.out.blocks[block].terminator else {
                continue;
            };
            let resume = &self.out.semantics.resumes[id];
            let Some(tag) = resume.site_tag else { continue };
            let ValueKind::BlockParam { block: caller, .. } = self.out.values[tag].kind else {
                unreachable!()
            };
            if dom.dominates(caller, block) {
                continue;
            }
            let activation = resume.activation;
            self.cx.origin = self.out.values[tag].origin;
            let place = *slots.entry(activation).or_insert_with(|| {
                let local = self.out.locals.push(Local {
                    name: format!("__site_{}", activation.0),
                    ty: Type::I32,
                    kind: LocalKind::SiteTag { activation },
                    checked_local: None,
                    mutable: true,
                    borrowed: false,
                    origin: self.cx.origin,
                });
                let place = self.root(local);
                self.cx.block = caller;
                self.store(place, tag);
                place
            });
            self.cx.block = block;
            let access = self.out.semantics.accesses.push(AccessPlan {
                place,
                acquisition: Acquisition::Read,
            });
            let live = self.emit(
                InstKind::Acquire(access),
                MirTy::SiteTag(activation),
                Type::I32,
            );
            self.out.semantics.resumes[id].site_tag = Some(live);
        }
    }
    pub(super) fn effect(&mut self, op: &mut ObligationOp) {
        use ObligationOp::*;
        match op {
            EnterScope {
                registrar,
                deadline,
            } => {
                *registrar = self.local(*registrar);
                *deadline = deadline.map(|v| self.val(v))
            }
            EnterCancelContext { slot, deadline } => {
                *slot = self.local(*slot);
                *deadline = self.val(*deadline)
            }
            ExitCancelContext { slot }
            | CancelScope { registrar: slot }
            | DrainScope { registrar: slot }
            | InitGpuScope { slot }
            | DropLocal { local: slot } => *slot = self.local(*slot),
            DrainGpu { slot, pending } => {
                *slot = self.local(*slot);
                *pending = self.optional(*pending)
            }
            DropValue { value } | ReportError { value } => *value = self.val(*value),
            EndProjection {
                activation,
                binding,
            } => {
                *activation = self.cx.frame.opens[activation];
                *binding = self.local(*binding)
            }
            StorageDead { .. }
            | ProtectPlace { .. }
            | IterationInvariant { .. }
            | EndStep { .. }
            | BindProjection { .. }
            | BindAlias { .. }
            | LiveUses(_) => unreachable!("analysis-only effect"),
        }
    }
}
