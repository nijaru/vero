use super::*;

/// Names and work queues belong to one input body. The output arenas and
/// specialized SSA facts remain shared across every suspension.
pub(super) struct Context<'p> {
    pub(super) input: &'p Body<Type, Generic>,
    pub(super) frame: Frame,
    pub(super) pack: Vec<LocalId>,
    pub(super) spread: BTreeSet<ValueId>,
    pub(super) pending_blocks: BTreeMap<PendingExitId, BTreeSet<BlockId>>,
    pub(super) block: BlockId,
    pub(super) origin: OriginId,
    pub(super) inline: Option<Box<Inline<'p>>>,
    origins: usize,
    scopes: usize,
    exits: usize,
    traps: usize,
}

pub(super) struct Inline<'p> {
    caller: Context<'p>,
    pub(super) activation: OpenId,
    hit: BlockId,
    // Only materialize a finish block when a completion actually survives.
    pub(super) finish: Option<BlockId>,
}

impl<'p> Context<'p> {
    pub(super) fn new(input: &'p Body<Type, Generic>, subst: Vec<Type>) -> Self {
        Self {
            input,
            frame: Frame {
                subst,
                ..Default::default()
            },
            pack: vec![],
            spread: input
                .semantics
                .calls
                .iter()
                .flat_map(|c| &c.args)
                .filter(|a| a.is_pack_spread)
                .map(|a| a.value)
                .collect(),
            pending_blocks: pending_blocks(input),
            block: BlockId(0),
            origin: OriginId(0),
            inline: None,
            origins: 0,
            scopes: 0,
            exits: 0,
            traps: 0,
        }
    }
    pub(super) fn origin(&self, id: OriginId) -> OriginId {
        OriginId::new(self.origins + id.index())
    }
    pub(super) fn scope(&self, id: ScopeId) -> ScopeId {
        ScopeId::new(self.scopes + id.index())
    }
    pub(super) fn exit(&self, id: ExitSiteId) -> ExitSiteId {
        ExitSiteId::new(self.exits + id.index())
    }
    pub(super) fn trap(&self, id: TrapId) -> TrapId {
        TrapId::new(self.traps + id.index())
    }

    fn import(&mut self, out: &mut Body<Type, Specialized>, parent: ScopeId) {
        self.origins = out.source.spans.len();
        self.scopes = out.scopes.len();
        self.exits = out.semantics.exit_sites.len();
        self.traps = out.semantics.traps.len();
        for &span in self.input.source.spans.iter() {
            out.source.push(span);
        }
        for s in self.input.scopes.iter() {
            out.scopes.push(Scope {
                parent: Some(s.parent.map_or(parent, |id| self.scope(id))),
                origin: self.origin(s.origin),
            });
        }
        for s in self.input.semantics.exit_sites.iter() {
            out.semantics.exit_sites.push(ExitSite {
                origin: self.origin(s.origin),
                exit: s.exit,
            });
        }
        for t in self.input.semantics.traps.iter() {
            out.semantics.traps.push(TrapPlan {
                origin: self.origin(t.origin),
                message: t.message.clone(),
            });
        }
    }
}

impl Instance<'_, '_> {
    pub(super) fn inline_accessor(&mut self, id: OpenId) -> Result<OpenId> {
        let mut open = self.cx.input.semantics.opens[id].clone();
        let OpenTarget::Call {
            receiver,
            args,
            hit,
            finish,
        } = open.target
        else {
            unreachable!()
        };
        let input = &self.spec.generic.functions[&open.accessor].0;
        let subst: Vec<_> = std::mem::take(&mut open.type_args)
            .iter()
            .map(|t| self.concrete(t))
            .collect();
        let f = &self.spec.src.functions[open.accessor.0];
        let shapes: BTreeMap<_, _> = std::mem::take(&mut open.callable_args)
            .iter()
            .map(|(i, v)| (f.params[*i].local, self.src(self.val(*v))))
            .collect();
        open.accessor = self.spec.request_shaped_fn(
            open.accessor,
            subst.clone(),
            shapes.clone(),
            BTreeMap::new(),
        );
        open.pending_spec = self.pending(open.pending_spec);
        let binding = self.local(open.binding);
        open.binding = binding;
        let entry = self.fresh();
        open.target = OpenTarget::Inlined(Edge::goto(entry));
        let activation = self.out.semantics.opens.push(open);
        self.cx.frame.opens.insert(id, activation);
        self.out.locals[binding].kind = LocalKind::ProjectionBinding { activation };
        let scope = self
            .cx
            .input
            .obligations
            .iter()
            .find(|o| o.kind == ObligationKind::AccessorActivation(id))
            .unwrap()
            .scope;
        let scope = self.cx.scope(scope);
        self.out.obligations.push(Obligation {
            scope,
            kind: ObligationKind::AccessorActivation(activation),
        });
        let values: Vec<_> = std::iter::once((0, self.val(receiver)))
            .chain(args.iter().map(|&(i, v)| (i, self.val(v))))
            .collect();
        let mut provider = Context::new(input, subst);
        provider.frame.blocks.insert(input.entry, entry);
        provider.import(&mut self.out, scope);
        let mut caller = std::mem::replace(&mut self.cx, provider);
        // Run only the hit path while suspended, not sibling work from before
        // the open. The finish block is reachable only on provider completion.
        let work = std::mem::take(&mut caller.frame.work);
        self.cx.inline = Some(Box::new(Inline {
            caller,
            activation,
            hit: hit.target,
            finish: None,
        }));
        self.cx.block = self.schedule(input.entry);
        let params: BTreeMap<_, _> = input
            .locals
            .iter_enumerated()
            .filter_map(|(id, l)| match l.kind {
                LocalKind::Param { index, intent } => Some((index, (id, intent))),
                _ => None,
            })
            .collect();
        for (index, value) in values {
            let (param, intent) = params[&index];
            let shape = input.locals[param]
                .checked_local
                .and_then(|k| shapes.get(&k))
                .cloned();
            let local = self.refined_local(param, shape);
            self.cx.origin = self.out.locals[local].origin;
            let indirect =
                index == 0 || crate::mir::lower::indirect_input(intent, &self.out.locals[local].ty);
            let value = self.normalize(value, indirect);
            self.out.locals[local].kind = LocalKind::User;
            self.out.locals[local].borrowed = indirect;
            let place = self.root(local);
            self.store(place, value);
        }
        self.run()?;
        let inline = self.cx.inline.take().unwrap();
        self.cx = inline.caller;
        self.cx.frame.work = work;
        if let Some(end) = inline.finish {
            self.cx.frame.blocks.insert(finish.target, end);
            self.schedule(finish.target);
        }
        Ok(activation)
    }

    pub(super) fn suspend(&mut self, address: ValueId, resume: BlockId) -> Result<Terminator> {
        let address = self.val(address);
        let mut inline = self.cx.inline.take().unwrap();
        let activation = inline.activation;
        // Resolve the shared caller once, in its own substitution/loop frame.
        // A diverging caller never activates post-yield code (including comptime loops).
        std::mem::swap(&mut self.cx, &mut inline.caller);
        let hit = self.schedule(inline.hit);
        self.run()?;
        std::mem::swap(&mut self.cx, &mut inline.caller);
        self.cx.inline = Some(inline);
        let target = self
            .resumed
            .contains(&activation)
            .then(|| self.schedule(resume));
        let sites = self.sites.entry(activation).or_default();
        let site_index = sites.len() as u32;
        sites.push((self.cx.block, target));
        let id = self.out.semantics.yields.push(YieldPlan {
            activation,
            site_index,
            address,
            caller_body: Edge::with_args(hit, [address]),
        });
        Ok(Terminator::AccessorYield(id))
    }
}
