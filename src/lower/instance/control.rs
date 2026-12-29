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
                p.activation = self.activation(p.activation);
                let site = (p.activation, p.site_index);
                self.frame.yielded.insert(site);
                if let Some(target) = self.frame.waiting.remove(&site) {
                    self.schedule(target);
                }
                p.address = self.val(p.address);
                self.edge(&mut p.caller_body);
                *id = self.out.semantics.yields.push(p)
            }
            Resume(id) => {
                let mut p = s.resumes[*id].clone();
                p.activation = self.activation(p.activation);
                p.pending = p.pending.map(|v| self.val(v));
                p.site_tag = p.site_tag.map(|v| self.val(v));
                for target in &mut p.targets {
                    // A shared resume can only enter a continuation after that
                    // provider site yielded, not merely because another site did.
                    let site = (p.activation, target.site_index);
                    if self.frame.yielded.contains(&site) {
                        self.edge(&mut target.edge);
                    } else {
                        let e = &mut target.edge;
                        self.frame.waiting.insert(site, e.target);
                        e.target = self.reserve(e.target);
                        for a in &mut e.arguments {
                            *a = self.val(*a);
                        }
                    }
                }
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
