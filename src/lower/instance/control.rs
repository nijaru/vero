use super::*;
impl Instance<'_, '_> {
    // A shared resume can reach the continuation of a provider in another
    // arm before traversal visits its OpenAccessor. Reserve its identity now.
    pub(super) fn activation(&mut self, id: OpenId) -> OpenId {
        *self.frame.opens.entry(id).or_insert_with(|| {
            self.out
                .semantics
                .opens
                .push(self.input.semantics.opens[id].clone())
        })
    }
    pub(super) fn terminator(&mut self, mut t: Terminator) -> Result<Terminator> {
        use Terminator::*;
        let s = &self.input.semantics;
        if let ComptimeBranch(id) = t {
            let p = &s.comptime_branches[id];
            let take = match &p.predicate {
                MirComptimePredicate::Target(b) => *b,
                MirComptimePredicate::Capability(ty, w) => {
                    let empty = GenericParams::default();
                    let w = w.substitute_and_normalize(self.spec.src, &empty, &self.frame.subst);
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
                for v in &mut op.operands {
                    *v = self.val(*v)
                }
                *operation = self.out.semantics.checked_ops.push(op);
                self.edge(trap);
                self.edge(success)
            }
            OpenAccessor(id) => {
                let mut p = s.opens[*id].clone();
                self.edge(&mut p.provider_entry);
                p.pending_spec = self.pending(p.pending_spec);
                let n = self.activation(*id);
                let args = std::mem::take(&mut p.type_args)
                    .iter()
                    .map(|t| self.concrete(t))
                    .collect();
                let f = &self.spec.src.functions[p.accessor.0];
                let shapes = std::mem::take(&mut p.callable_args)
                    .iter()
                    .map(|(index, v)| (f.params[*index].local, self.src(self.val(*v))))
                    .collect();
                p.accessor = self
                    .spec
                    .request_shaped_fn(p.accessor, args, shapes, BTreeMap::new());
                p.binding = self.local(p.binding);
                self.out.locals[p.binding].kind = LocalKind::ProjectionBinding { activation: n };
                self.out.semantics.opens[n] = p;
                for o in self.input.obligations.iter() {
                    if o.kind == ObligationKind::AccessorActivation(*id) {
                        self.out.obligations.push(Obligation {
                            scope: o.scope,
                            kind: ObligationKind::AccessorActivation(n),
                        });
                    }
                }
                *id = n
            }
            AccessorYield(id) => {
                let mut p = s.yields[*id].clone();
                // Resolve the provider continuation in this iteration, not in
                // the shared caller's frame. A diverging caller may have no resume.
                let target = s
                    .resumes
                    .iter()
                    .find(|r| r.activation == p.activation)
                    .and_then(|r| r.targets.iter().find(|t| t.site_index == p.site_index))
                    .map(|t| t.edge.target);
                p.activation = self.activation(p.activation);
                let sites = self.sites.entry(p.activation).or_default();
                p.site_index = sites.len() as u32;
                if let Some(target) = target {
                    self.frame.waiting.push((p.activation, sites.len(), target));
                }
                sites.push((self.block, None));
                p.address = self.val(p.address);
                p.caller_body = Edge::with_args(self.schedule(p.caller_body.target), [p.address]);
                *id = self.out.semantics.yields.push(p)
            }
            Resume(id) => {
                let mut p = s.resumes[*id].clone();
                p.activation = self.activation(p.activation);
                p.pending = p.pending.map(|v| self.val(v));
                self.resumed.insert(p.activation);
                p.site_tag = None;
                p.targets = Box::new([]);
                *id = self.out.semantics.resumes.push(p)
            }
            DispatchPending(id) => {
                let mut p = s.dispatches[*id].clone();
                p.spec = self.pending(p.spec);
                p.pending = p.pending.map(|v| self.val(v));
                for arm in &mut p.arms {
                    self.edge(&mut arm.edge)
                }
                *id = self.out.semantics.dispatches.push(p)
            }
            Return(v) => *v = v.map(|v| self.val(v)),
            Trap(_) | Unreachable => (),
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
            | DropLocal { local: slot }
            | StorageDead { local: slot } => *slot = self.local(*slot),
            DrainGpu { slot, pending } => {
                *slot = self.local(*slot);
                *pending = pending.map(|v| self.val(v))
            }
            DropValue { value } | ReportError { value } => *value = self.val(*value),
            EndProjection {
                activation,
                binding,
            } => {
                *activation = self.activation(*activation);
                *binding = self.local(*binding)
            }
            ProtectPlace { place, .. } => *place = self.place(*place),
        }
    }
}
