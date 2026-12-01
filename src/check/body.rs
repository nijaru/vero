mod acquisition;
mod applications;
mod assignment;
mod calls;
mod capabilities;
mod cleanup;
mod control;
mod declaration_choices;
mod destructuring;
mod effects;
mod envelopes;
mod exchange;
mod fields;
mod functions;
mod guards;
mod indexing;
mod inputs;
mod joins;
mod list_members;
mod matching;
mod memory;
mod operators;
mod outgoing;
mod ownership;
mod pipes;
mod preparation;
mod publication;
mod reachability;
mod receivers;
mod references;
mod selection;
mod trait_relays;

use super::{
    Names,
    authority::{self, Proofs},
    flow::Flow,
    inference::Inference,
    typing::{self, Typing},
};
use crate::ast;
use crate::ir::borrowing::{Borrowing, Component};
use crate::ir::incoming::Incoming;
use crate::ir::loans::{Access, Loans, Site, Target};
use crate::ir::origins::Origin;
use crate::ir::{self, CheckedProgram, Expr, ExprKind, Place, PlaceRoot, Ty};
use crate::source::{Diagnostic, Result, Span};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Initialization {
    Uninitialized,
    Initialized,
    Conditional,
}

impl Initialization {
    fn is_initialized(self) -> bool {
        self == Self::Initialized
    }

    fn may_be_initialized(self) -> bool {
        self != Self::Uninitialized
    }

    fn join(self, other: Self) -> Self {
        if self == other {
            self
        } else {
            Self::Conditional
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
struct State {
    alive: bool,
    moved_at: BTreeMap<Vec<Component>, Span>,
    borrowing: Borrowing,
    // Only a checked initializer of an immutable whole pointer can supply this.
    case_targets: Option<BTreeSet<ir::Tag>>,
}

impl State {
    fn may_own(&self, local: usize, frame: &capabilities::Frame) -> bool {
        self.alive && frame.initialization(local).may_be_initialized()
    }
}

pub(super) struct Prepared {
    flow: Flow,
    typing: Typing,
    numbers: super::inference::Numbers,
}

impl Prepared {
    pub fn close_environments(&self, program: &mut CheckedProgram) {
        // An inner literal used as an initializer registers its environment
        // before the enclosing environment. Close in that dependency order.
        let mut environments = self.flow.environments.values().collect::<Vec<_>>();
        environments.sort_unstable_by_key(|environment| environment.record);
        for environment in environments {
            let fields: Vec<_> = environment
                .fields
                .iter()
                .enumerate()
                .map(|(index, &site)| {
                    let origin = Origin::Parameter {
                        owner: crate::ir::origins::Owner::Record(environment.record),
                        index: environment.origin_prefix + index,
                    };
                    let ty = match self.typing.ty(site).clone() {
                        Ty::Reference {
                            access, referent, ..
                        } => Ty::Reference {
                            origin,
                            access,
                            referent,
                        },
                        Ty::ByteView(_) => Ty::ByteView(origin),
                        Ty::TextView(_) => Ty::TextView(origin),
                        ty => ty,
                    };
                    ir::Field {
                        name: format!("$capture{index}"),
                        ty,
                        public: false,
                    }
                })
                .collect();
            let inhabited = fields.iter().all(|field| program.inhabited(&field.ty));
            let contains_borrow = fields
                .iter()
                .any(|field| program.contains_borrow(&field.ty));
            let record = &mut program.records[environment.record];
            record.inhabited = inhabited;
            record.contains_borrow = contains_borrow;
            record.fields = fields;
        }
    }

    #[cfg(test)]
    pub fn resolve(
        program: &CheckedProgram,
        names: &Names<'_>,
        module: usize,
        function: usize,
        syntax: &ast::Function,
    ) -> Result<Self> {
        Self::with_flow(
            program,
            names,
            module,
            function,
            syntax,
            Flow::resolve(syntax)?,
        )
    }

    pub fn with_flow(
        program: &CheckedProgram,
        names: &Names<'_>,
        module: usize,
        function: usize,
        syntax: &ast::Function,
        mut flow: Flow,
    ) -> Result<Self> {
        let (typing, numbers) =
            Typing::resolve(program, names, module, function, syntax, &mut flow)?;
        flow.liveness(
            &syntax.body,
            typing.uninhabited_sites(program),
            typing.indices.clone(),
            typing.index_metadata_places.clone(),
            typing.local_places.clone(),
        );
        Ok(Self {
            flow,
            typing,
            numbers,
        })
    }
}

pub(super) struct FunctionChecker<'a> {
    program: &'a CheckedProgram,
    suppliers: &'a super::families::Suppliers<'a>,
    warnings: &'a mut Vec<Diagnostic>,
    function: usize,
    locals: Vec<ir::Local>,
    depth: usize,
    flow: Flow,
    typing: Typing,
    states: BTreeMap<usize, State>,
    cleanup_regions: ir::cleanup::Regions<cleanup::Owner>,
    alternative_work: super::typing::PatternBudget,
    incoming_contents: BTreeMap<Incoming, Borrowing>,
    temporary_contents: BTreeMap<Span, cleanup::Temporary>,
    members: Vec<memory::Member>,
    live: super::flow::Live,
    loans: Loans,
    capabilities: capabilities::Frame,
    inference: Inference,
    inferred_applications: BTreeSet<(Span, Origin)>,
    active_arguments: Vec<preparation::Preparation>,
    pipe_inputs: BTreeMap<Span, pipes::Staged>,
    active_values: Vec<ir::capabilities::Position>,
    // Pending abstract effects own observations, not extra live descriptors.
    // Nested cleanup must retain their captured addresses and prospective images.
    effect_observations: Vec<ir::capabilities::Position>,
    proofs: Proofs,
    controls: Vec<control::Target>,
    hypothetical_bindings: Vec<BTreeSet<usize>>,
    index_storage: Vec<indexing::CapturedStorage>,
    guard_views: BTreeMap<usize, guards::View>,
    guard_slots: BTreeSet<Span>,
    inspected_heads: BTreeSet<Span>,
}

impl<'a> FunctionChecker<'a> {
    pub(super) fn new(
        suppliers: &'a super::families::Suppliers<'a>,
        warnings: &'a mut Vec<Diagnostic>,
        function: usize,
        prepared: Prepared,
    ) -> Self {
        let program = suppliers.program;
        let Prepared {
            flow,
            typing,
            numbers,
        } = prepared;
        // Lexical metadata exists independently of storage activation. A
        // nonreturning RHS skips its target's declarations, not their IDs.
        let locals = program.signatures[function]
            .params
            .iter()
            .enumerate()
            .map(|(id, parameter)| ir::Local {
                name: parameter.name.clone(),
                ty: typing.local(id).clone(),
                mutable: parameter.mutable,
                parameter: true,
                depth: 1,
            })
            .chain(
                flow.declarations
                    .iter()
                    .map(|(&id, declaration)| ir::Local {
                        name: declaration.name.clone(),
                        ty: typing.local(id).clone(),
                        mutable: declaration.mutable,
                        parameter: false,
                        depth: declaration.depth,
                    }),
            )
            .collect();
        let mut checker = Self {
            program,
            suppliers,
            warnings,
            function,
            locals,
            depth: 0,
            flow,
            typing,
            states: BTreeMap::new(),
            cleanup_regions: ir::cleanup::Regions::default(),
            alternative_work: super::typing::PatternBudget::new(),
            incoming_contents: BTreeMap::new(),
            temporary_contents: BTreeMap::new(),
            members: Vec::new(),
            live: super::flow::Live::new(),
            loans: Loans::default(),
            capabilities: capabilities::Frame::default(),
            inference: Inference::with_numbers(numbers, function),
            inferred_applications: BTreeSet::new(),
            active_arguments: vec![],
            pipe_inputs: BTreeMap::new(),
            active_values: vec![],
            effect_observations: vec![],
            proofs: Proofs::default(),
            controls: vec![],
            hypothetical_bindings: vec![],
            index_storage: Vec::new(),
            guard_views: BTreeMap::new(),
            guard_slots: BTreeSet::new(),
            inspected_heads: BTreeSet::new(),
        };
        for (id, parameter) in program.signatures[function].params.iter().enumerate() {
            checker.bind(id, Borrowing::default());
            checker
                .cleanup_regions
                .register_parameter(cleanup::Owner::Local(id));
            for (component, leaf) in program.borrow_leaves(&parameter.ty) {
                let leaf = leaf.ty();
                if let Ty::Parameter(type_parameter) = leaf {
                    let exposure = ir::borrowing::Exposure::Full;
                    checker
                        .states
                        .get_mut(&id)
                        .expect("new binding")
                        .borrowing
                        .insert_family(
                            component.clone(),
                            ir::borrowing::Family::incoming(
                                type_parameter,
                                Incoming::new(id, component.clone()),
                                exposure,
                                ir::capabilities::Position::Local(id, component),
                            ),
                        );
                    continue;
                }
                let incoming = Incoming::new(id, component.clone());
                let loan = checker.loans.issue(
                    Site::Incoming(incoming.clone()),
                    leaf.borrow().expect("borrow component").1,
                    Some(Target::Incoming(incoming.clone())),
                    [],
                );
                if matches!(leaf, Ty::Reference { .. }) {
                    checker.seed_incoming(&Incoming::new(id, component.clone()));
                }
                let position = ir::capabilities::Position::Local(id, component.clone());
                checker.capabilities.seed_input(
                    position.clone(),
                    capabilities::Value::incoming(
                        incoming,
                        leaf.borrow().expect("input descriptor").1,
                        loan,
                        if leaf.borrow().expect("input descriptor").1 == Access::Exclusive {
                            authority::proof::Proof::yes()
                        } else {
                            authority::proof::Proof::no()
                        },
                    ),
                );
                let borrowing = &mut checker.states.get_mut(&id).expect("new binding").borrowing;
                borrowing.insert(component.clone(), [loan]);
                borrowing.locate(&component, [position]);
            }
            checker.capabilities.seed_sum_shapes(
                program,
                &parameter.ty,
                &checker.states[&id].borrowing,
            );
        }
        checker
    }

    pub(super) fn finish(
        mut self,
        mut body: crate::ir::Block,
        span: Span,
    ) -> Result<authority::Draft> {
        self.verify_declared_builtin(&body, span)?;
        self.verify_policy_relay(&body, span)?;
        // An exact bound relay has no local owners or intervening effects.
        // Its whole outcome and continuing receiver are checked together at
        // concrete calls; don't publish an ordinary opaque-family vacancy.
        let deferred = self
            .program
            .traits
            .bound_relays
            .contains_key(&self.function)
            && body.tail.as_deref().is_some_and(|tail| {
                matches!(
                    tail.kind,
                    ExprKind::Call {
                        target: ir::Call::Bound(_),
                        ..
                    }
                )
            });
        if body.ty != Ty::Never && !deferred {
            let _ = self.consume_block_result(&body);
            let retained = body
                .tail
                .as_ref()
                .map_or_else(Borrowing::default, |tail| tail.borrowing.clone());
            self.cleanup_edge(0, span, &retained, &Default::default(), (0, 0))?;
        }
        self.validate_inference(span)?;
        self.resolve_applications(None)?;
        self.inference.validate_types(
            self.program,
            &self.program.signatures[self.function],
            None,
            true,
        )?;
        self.inference.finish(&mut self.locals, &mut body);
        Ok(authority::Draft {
            function: crate::ir::Function {
                capabilities: ir::capabilities::Capabilities::default(),
                locals: self.locals,
                loans: self.loans,
                body,
            },
            proofs: self.proofs,
        })
    }

    fn bind(&mut self, id: usize, mut borrowing: Borrowing) -> usize {
        if !self.locals[id].parameter {
            assert_eq!(
                self.locals[id].depth, self.depth,
                "resolved lexical binding depth"
            );
        }
        borrowing
            .presence
            .complete(self.program, &self.locals[id].ty);
        let borrowing = self.locate_storage(&PlaceRoot::Local(id), &[], &borrowing, false, None);
        for bindings in &mut self.hypothetical_bindings {
            bindings.insert(id);
        }
        self.initialize_owned(PlaceRoot::Local(id));
        self.states.insert(
            id,
            State {
                alive: true,
                moved_at: BTreeMap::new(),
                borrowing,
                case_targets: None,
            },
        );
        id
    }

    fn expression(&self, ty: Ty, kind: ExprKind, span: Span) -> Expr {
        Expr {
            ty: self.inference.ty(&ty),
            kind,
            span,
            place: None,
            temporary: None,
            borrowing: Borrowing::default(),
            case_targets: None,
        }
    }

    fn static_view(&mut self, ty: Ty, bytes: Vec<u8>, span: Span, slot: Option<usize>) -> Expr {
        use ir::capabilities::Position;
        let (site, position) = match slot {
            Some(slot) => (
                Site::DefaultArgument(span, slot),
                Position::DefaultArgument(span, slot),
            ),
            None => (Site::Literal(span), Position::Expression(span, vec![])),
        };
        let loan = self
            .loans
            .issue(site, Access::Shared, Some(Target::Static), []);
        let mut value = self.expression(ty, ExprKind::Bytes(bytes), span);
        self.capabilities.seed(
            position.clone(),
            capabilities::Value {
                supply: capabilities::Supply::real(),
                access: Access::Shared,
                places: BTreeSet::new(),
                address: capabilities::Address::Exact,
                opaque: capabilities::Opaque::None,
                loans: [loan].into(),
                validity: crate::check::validity::Validity::target(Target::Static),
                derived: authority::proof::Proof::no(),
            },
        );
        value.borrowing.insert(vec![], [loan]);
        value.borrowing.locate(&[], [position]);
        value
    }

    fn mismatch(&self, span: Span, actual: &Ty, expected: &Ty) -> Diagnostic {
        Diagnostic::new(
            span,
            "T001",
            format!(
                "expected {}, found {}",
                self.program.type_name(expected),
                self.program.type_name(actual)
            ),
        )
    }

    fn expect(&self, expression: &Expr, expected: &Ty) -> Result<()> {
        self.expect_contents(
            &expression.ty,
            &expression.borrowing,
            expected,
            expression.span,
        )
    }

    fn expect_contents(
        &self,
        actual: &Ty,
        borrowing: &Borrowing,
        expected: &Ty,
        span: Span,
    ) -> Result<()> {
        let compatible = !self.program.inhabited(actual)
            || (!(expected.borrow().is_some() && !borrowing.has_capabilities())
                && self.compatible_contents(actual, borrowing, expected, false));
        if !compatible {
            if self.program.contains_borrow(actual)
                && self.program.contains_borrow(expected)
                && self.inference.ty(actual).physical() == self.inference.ty(expected).physical()
            {
                return Err(Diagnostic::new(
                    span,
                    "B003",
                    "borrow does not outlive the required origin",
                ));
            }
            return Err(self.mismatch(span, actual, expected));
        }
        Ok(())
    }

    fn available(&self, place: &Place, span: Span) -> Result<()> {
        self.available_storage_lifetime(place, span)?;
        for target in self.physical(place) {
            self.available_when_selected(&target, true, span, |frame| {
                frame.physical(place).contains(&target)
            })?;
        }
        Ok(())
    }

    fn available_storage_lifetime(&self, place: &Place, span: Span) -> Result<()> {
        for place in self.physical(place) {
            if let PlaceRoot::Member(scope) = &place.root
                && !self.members.iter().any(|member| member.scope == *scope)
            {
                return Err(Diagnostic::new(
                    span,
                    "B003",
                    "borrow would outlive its cleanup member",
                ));
            }
            if let PlaceRoot::Temporary(owner) = &place.root
                && !self.temporary_contents.contains_key(owner)
            {
                return Err(Diagnostic::new(
                    span,
                    "B003",
                    "borrow would outlive its owner",
                ));
            }
            if let Some(id) = place.local() {
                let Some(state) = self.states.get(&id) else {
                    return Err(Diagnostic::new(
                        span,
                        "B003",
                        "borrow would outlive its owner",
                    ));
                };
                if !state.alive {
                    return Err(Diagnostic::new(
                        span,
                        "B003",
                        "borrow would outlive its owner",
                    ));
                }
            }
        }
        Ok(())
    }

    fn conflict(&mut self, place: &Place, exclusive: bool, span: Span) -> Result<()> {
        self.storage_conflict(place, exclusive, false, span)
    }

    fn conflict_reservation(&mut self, place: &Place, span: Span) -> Result<()> {
        self.storage_conflict(place, true, true, span)
    }

    fn storage_conflict(
        &mut self,
        place: &Place,
        exclusive: bool,
        reserving: bool,
        span: Span,
    ) -> Result<()> {
        use authority::proof::Proof;
        let places = self.physical(place);
        let (authorized, holder) = match &place.root {
            PlaceRoot::Through {
                positions, holder, ..
            } => (positions.as_slice(), holder.as_ref()),
            _ => (&[][..], None),
        };
        let opaque = self.access_provenance(place);
        if exclusive && !reserving {
            let held = self.held_positions();
            let holders = self.actual_arguments().chain(held.iter());
            for holder in holders {
                let guards = &self.capabilities.value(holder).validity.guards;
                if !guards
                    .iter()
                    .any(|guard| places.iter().any(|target| guard.overlaps(target)))
                {
                    continue;
                }
                let relevant = authorized
                    .iter()
                    .filter(|accessed| {
                        self.capabilities
                            .value(accessed)
                            .separation_from(&places, &opaque)
                            != Proof::yes()
                    })
                    .collect::<Vec<_>>();
                if relevant.is_empty()
                    || !relevant
                        .iter()
                        .all(|target| self.capabilities.storage_permitted(holder, target))
                {
                    return Err(Diagnostic::new(
                        span,
                        "B002",
                        "live child protects borrowed descriptor storage",
                    ));
                }
            }
        }
        if exclusive {
            for captured in &self.index_storage {
                if self.physical(&captured.place).iter().any(|container| {
                    places.iter().any(|target| {
                        target.root == container.root
                            && container.fields.starts_with(&target.fields)
                    })
                }) {
                    let permission = self.joint_place_access(place, &captured.place);
                    if permission == Proof::no() {
                        return Err(Diagnostic::new(
                            span,
                            "B002",
                            "mutation would invalidate captured indexed storage",
                        )
                        .related(captured.span, "containing storage captured here"));
                    }
                    if permission != Proof::yes() {
                        self.proofs.accesses.push(authority::Access {
                            kind: authority::Requirement::Authority,
                            permission,
                            span,
                        });
                    }
                }
            }
            self.check_pending_access(place, span)?;
        }
        let active = self.actual_arguments().cloned().collect::<Vec<_>>();

        // DATA, including referenced components, was frozen recursively when
        // each argument was prepared. Following mutable current contents here
        // would retarget reservations and discard readonly-route downgrades.
        for position in active {
            let value = self.capabilities.value(&position);
            if !((exclusive && !reserving) || value.access == Access::Exclusive) {
                continue;
            }
            let apart = value.separation_from(&places, &opaque);
            if apart == Proof::yes() {
                continue;
            }
            let relevant = authorized
                .iter()
                .filter(|accessed| {
                    self.capabilities.separation_between(&position, accessed) != Proof::yes()
                })
                .collect::<Vec<_>>();
            if !authorized.is_empty() && relevant.is_empty() {
                continue;
            }
            // Reservations cannot use ancestry: both directions must prove
            // peers, even when signature candidate footprints overlap.
            let permission = if apart != Proof::no() {
                apart
            } else if relevant.is_empty() {
                Proof::no()
            } else {
                relevant.into_iter().fold(Proof::yes(), |proof, accessed| {
                    proof
                        .and(&self.capabilities.permission(&position, accessed))
                        .and(&self.capabilities.permission(accessed, &position))
                })
            };
            if permission == Proof::yes() {
                continue;
            }
            if permission == Proof::no() {
                return Err(Diagnostic::new(
                    span,
                    "B002",
                    "overlapping call arguments violate exclusive access",
                ));
            }
            self.proofs.accesses.push(authority::Access {
                kind: authority::Requirement::Authority,
                permission,
                span,
            });
        }
        if !exclusive
            && !authorized.is_empty()
            && authorized
                .iter()
                .all(|position| self.capabilities.value(position).access == Access::Shared)
        {
            return Ok(());
        }
        let retained = self.held_positions();
        for position in retained {
            // Exact holders and typed current-value observations permit only
            // reflexive exercise, not independent peer authority. Every distinct
            // candidate, real child and reservation still checks; historical
            // acquired/prepared values cannot regain current identity.
            let value = self.capabilities.value(&position);
            if !((exclusive && !reserving) || value.access == Access::Exclusive) {
                continue;
            }
            let apart = value.separation_from(&places, &opaque);
            if apart == Proof::yes() {
                continue;
            }
            let relevant = authorized
                .iter()
                .filter(|accessed| {
                    self.capabilities.separation_between(&position, accessed) != Proof::yes()
                })
                .collect::<Vec<_>>();
            if !authorized.is_empty() && relevant.is_empty() {
                continue;
            }
            let permission = if apart != Proof::no() {
                apart
            } else if relevant.is_empty() {
                Proof::no()
            } else {
                relevant.into_iter().fold(Proof::yes(), |proof, accessed| {
                    proof.and(&holder.map_or_else(
                        || {
                            if !exclusive && !reserving {
                                self.capabilities.shared_permission(&position, accessed)
                            } else {
                                self.capabilities
                                    .observation_permission(&position, accessed)
                            }
                        },
                        |holder| {
                            self.capabilities
                                .holder_permission(&position, accessed, holder)
                        },
                    ))
                })
            };
            if permission == Proof::yes() {
                continue;
            }
            if permission == Proof::no() {
                let diagnostic = Diagnostic::new(
                    span,
                    "B002",
                    "live loan prevents conflicting storage access; end the conflicting loan before this use",
                );
                let diagnostic = match value.loans.iter().find_map(|&loan| {
                    self.loans
                        .places([loan])
                        .iter()
                        .any(|target| places.iter().any(|place| target.overlaps(place)))
                        .then(|| self.loans.origin(loan))
                        .flatten()
                }) {
                    Some(origin) => diagnostic.related(origin, "conflicting loan created here"),
                    None => diagnostic,
                };
                let use_site = self.live.locals().find_map(|&local| {
                    let state = self.states.get(&local)?;
                    if !state.may_own(local, &self.capabilities) {
                        return None;
                    }
                    state.borrowing.components().find_map(|(path, _)| {
                        let site = self.live.site(local, path)?;
                        // E.g. an indexed write can also use its own descriptor;
                        // do not label the conflicting operation as a later use.
                        if site.source == span.source
                            && site.start >= span.start
                            && site.end <= span.end
                        {
                            return None;
                        }
                        state
                            .borrowing
                            .positions_at(path)
                            .any(|held| held == &position)
                            .then_some(site)
                    })
                });
                return Err(match use_site {
                    Some(site) => {
                        diagnostic.related(site, "this use keeps the conflicting loan live")
                    }
                    None => diagnostic,
                });
            }
            self.proofs.accesses.push(authority::Access {
                kind: authority::Requirement::Authority,
                permission,
                span,
            });
        }
        Ok(())
    }

    fn writable(&mut self, place: &Place, span: Span) -> Result<()> {
        self.available(place, span)?;
        self.writable_storage(place, span)?;
        self.conflict(place, true, span)
    }

    fn writable_storage(&self, place: &Place, span: Span) -> Result<()> {
        let writable = match &place.root {
            PlaceRoot::Local(id) => self.locals[*id].mutable,
            PlaceRoot::Through { access, .. } => *access == Access::Exclusive,
            PlaceRoot::Temporary(_) => false,
            PlaceRoot::Member(_) => true,
            PlaceRoot::Incoming(_) => {
                unreachable!("canonical provenance is not a source place")
            }
        };
        if !writable {
            return Err(Diagnostic::new(
                span,
                "B004",
                "modification requires var storage or exclusive mut reference access",
            ));
        }
        Ok(())
    }

    pub(super) fn block(
        &mut self,
        syntax: &ast::Block,
        expected: Option<&Ty>,
    ) -> Result<ir::Block> {
        self.block_context(syntax, expected, true)
    }

    fn block_context(
        &mut self,
        syntax: &ast::Block,
        expected: Option<&Ty>,
        required: bool,
    ) -> Result<ir::Block> {
        self.depth += 1;
        self.cleanup_regions.push();
        self.block_contents(syntax, 0, expected, required)
    }

    // Replay a continuation in the original scope: no scope entry, no new
    // lexical identities. Every path owns completion of this scope exactly once.
    fn block_contents(
        &mut self,
        syntax: &ast::Block,
        start: usize,
        expected: Option<&Ty>,
        required: bool,
    ) -> Result<ir::Block> {
        let lexical_region = self.cleanup_regions.len() - 1;
        let mut statements = Vec::new();
        let mut terminated = false;
        for (index, statement) in syntax.statements.iter().enumerate().skip(start) {
            if terminated {
                return Err(Diagnostic::new(
                    statement.span,
                    "T002",
                    "unreachable statement",
                ));
            }
            if matches!(statement.kind, ast::StmtKind::Destructure { .. }) && {
                let facts = self.typing.destructure(statement.span);
                facts.candidates.len() > 1 || facts.failure.is_some()
            } {
                let result = self.declaration_continuation(syntax, index, expected, required)?;
                return Ok(ir::Block {
                    span: syntax.span,
                    ty: result.ty.clone(),
                    statements,
                    tail: Some(Box::new(result)),
                });
            }
            self.cleanup_regions.push();
            let checked = match &statement.kind {
                ast::StmtKind::Let {
                    name,
                    annotation,
                    value,
                    ..
                } => {
                    let annotation = annotation
                        .as_ref()
                        .map(|ty| self.local_type(ty))
                        .transpose()?;
                    if let Some(ty) = &annotation {
                        self.require_type(ty, statement.span)?;
                    }
                    let id = self.flow.bindings[&statement.span];
                    let value = self.expr(value, annotation.as_ref())?;
                    let value = if annotation.is_none() && value.ty.borrow().is_some() {
                        self.coerce(value, &self.typing.local(id).clone())?
                    } else {
                        value
                    };
                    let value = self.own(value)?;
                    if name != "_"
                        && self.ephemeral_borrow(
                            self.retained_places(value.borrowing.positions().cloned()),
                        )
                    {
                        return Err(Diagnostic::new(
                            value.span,
                            "B003",
                            "a view cannot retain a temporary owner; bind the owner first",
                        ));
                    }
                    if !self.program.inhabited(&value.ty) {
                        ir::Stmt::Expr(value)
                    } else {
                        // Metadata and IDs already exist; only a returning
                        // initializer activates initialized storage.
                        let local = self.bind(id, value.borrowing.clone());
                        if name == "_" {
                            ir::Stmt::Discard { local, value }
                        } else {
                            self.record_case_targets(local, &value);
                            ir::Stmt::Let { local, value }
                        }
                    }
                }
                ast::StmtKind::Destructure {
                    annotation, value, ..
                } => {
                    if let Some(syntax) = annotation {
                        let ty = self.local_type(syntax)?;
                        self.require_type(&ty, statement.span)?;
                    }
                    self.destructure(value, statement.span)?
                }
                ast::StmtKind::Assign {
                    operator: Some(operator),
                    target,
                    value,
                } => ir::Stmt::Expr(self.compound_assignment(
                    *operator,
                    target,
                    value,
                    statement.span,
                )?),
                ast::StmtKind::Assign {
                    operator: None,
                    target,
                    value,
                } => self.assignment(target, value, statement.span)?,
                ast::StmtKind::Return(value) => {
                    let value =
                        self.expr(value, Some(&self.program.signatures[self.function].result))?;
                    let value = self.own(value)?;
                    self.observe_return(&value)?;
                    ir::Stmt::Return(value)
                }
                ast::StmtKind::While {
                    condition, body, ..
                } => self.check_while(statement.span, condition, body)?,
                ast::StmtKind::Break { value, .. } => {
                    self.check_break(statement.span, value.as_ref())?
                }
                ast::StmtKind::Continue { .. } => self.check_continue(statement.span)?,
                ast::StmtKind::Expr(value) => {
                    let value = self.expr(value, None)?;
                    if self.program.inhabited(&value.ty) && self.program.must_use(&value.ty) {
                        return Err(Diagnostic::new(
                            value.span,
                            "T003",
                            "unused must-use value; bind, propagate, return, or explicitly discard it",
                        ));
                    }
                    if self.program.inhabited(&value.ty)
                        && value.ty != Ty::Unit
                        && value.ty != Ty::Never
                    {
                        self.warnings.push(Diagnostic::new(
                            value.span,
                            "W001",
                            "unused value; bind or use it, or write `let _ =` to discard it",
                        ));
                    }
                    ir::Stmt::Expr(self.own(value)?)
                }
            };
            match &checked {
                ir::Stmt::Let { local, .. } => self
                    .cleanup_regions
                    .register_in(lexical_region, cleanup::Owner::Local(*local)),
                ir::Stmt::Discard { local, .. } => {
                    self.cleanup_regions.register(cleanup::Owner::Local(*local))
                }
                ir::Stmt::Destructure { bindings, .. } => {
                    for binding in bindings.iter().filter(|binding| !binding.discard) {
                        self.cleanup_regions
                            .register_in(lexical_region, cleanup::Owner::Local(binding.local));
                    }
                }
                _ => {}
            }
            match &checked {
                ir::Stmt::Let { value, .. }
                | ir::Stmt::Discard { value, .. }
                | ir::Stmt::Destructure { value, .. }
                | ir::Stmt::Assign { value, .. }
                | ir::Stmt::Return(value)
                | ir::Stmt::Break {
                    value: Some(value), ..
                } => self.consume_temporary(value),
                _ => {}
            }
            terminated = match &checked {
                ir::Stmt::Return(_) | ir::Stmt::Break { .. } | ir::Stmt::Continue { .. } => true,
                ir::Stmt::While { continuing, .. } => !continuing,
                ir::Stmt::Expr(value) => !self.program.inhabited(&value.ty),
                _ => false,
            };
            if !terminated {
                // Stores have happened. Cleanup must see the DATA needed by
                // subsequent statements, not initializer/target liveness which
                // deliberately excludes the newly defined or replaced value.
                self.live = self.flow.after[&statement.span].clone();
            }
            self.end_cleanup_region(statement.span, !terminated)?;
            statements.push(checked);
        }
        self.cleanup_regions.push();
        let tail = if let Some(tail) = &syntax.tail {
            if terminated {
                return Err(Diagnostic::new(tail.span, "T002", "unreachable expression"));
            }
            let value = self.expr_context(tail, expected, true, required)?;
            let mut value = self.own(value)?;
            if !value.borrowing.is_empty()
                && (self.temporary_escapes(&value.borrowing)
                    || self
                        .retained_places(value.borrowing.positions().cloned())
                        .iter()
                        .any(|p| {
                            p.local()
                                .is_some_and(|id| self.locals[id].depth >= self.depth)
                        }))
            {
                return Err(Diagnostic::new(
                    value.span,
                    "B003",
                    "borrowed value escapes its owner scope",
                ));
            }
            // Tail bits survive independently of slots which hooks may write,
            // including Copy descriptors and mixed aggregate results.
            if self.program.inhabited(&value.ty) {
                value.borrowing = self.freeze_exit(&value.borrowing, syntax.span);
            }
            // The block's output belongs to the surrounding region. Transfer
            // before either the tail expression or lexical owners are cleaned.
            self.transfer_temporary(&value, syntax.span, lexical_region - 1, self.depth - 1);
            Some(Box::new(value))
        } else {
            None
        };
        let continuing = !terminated
            && tail
                .as_ref()
                .is_none_or(|value| self.program.inhabited(&value.ty));
        let values = self.active_values.len();
        if continuing && let Some(tail) = &tail {
            self.active_values
                .extend(tail.borrowing.positions().cloned());
        }
        self.live = self.flow.after[&syntax.span].clone();
        self.end_cleanup_region(syntax.span, continuing)?;
        let ty = if terminated
            || tail
                .as_ref()
                .is_some_and(|tail| !self.program.inhabited(&tail.ty))
        {
            Ty::Never
        } else {
            tail.as_ref().map_or(Ty::Unit, |value| value.ty.clone())
        };
        if let Some(expected) = expected
            && required
            && ty != *expected
            && ty != Ty::Never
            && !tail
                .as_ref()
                .is_some_and(|value| self.compatible(value, expected))
        {
            return Err(self.mismatch(syntax.span, &ty, expected));
        }
        self.end_cleanup_region(syntax.span, ty != Ty::Never)?;
        self.active_values.truncate(values);
        self.depth -= 1;
        Ok(ir::Block {
            span: syntax.span,
            statements,
            tail,
            ty,
        })
    }

    fn expr(&mut self, syntax: &ast::Expr, expected: Option<&Ty>) -> Result<Expr> {
        self.expr_access(syntax, expected, true)
    }

    fn expr_access(
        &mut self,
        syntax: &ast::Expr,
        expected: Option<&Ty>,
        reading: bool,
    ) -> Result<Expr> {
        self.capabilities.forget_expression(syntax.span);
        self.expr_context(syntax, expected, reading, true)
    }

    // Propagation guides constructors without coercing the whole Result:
    // success and error are checked independently after selecting their edges.
    fn expr_context(
        &mut self,
        syntax: &ast::Expr,
        expected: Option<&Ty>,
        reading: bool,
        required: bool,
    ) -> Result<Expr> {
        let Some(view) = self.typing.view(syntax.span) else {
            return self.raw_expression(syntax, expected, reading, required);
        };
        if matches!(view, typing::View::ExclusiveListSlice)
            && matches!(
                syntax.kind,
                ast::ExprKind::Borrow {
                    exclusive: true,
                    ..
                }
            )
        {
            // Immediate non-call borrows form the projected reference directly.
            return self.raw_expression(syntax, expected, reading, required);
        }
        let raw = self.typing.ty(syntax.span).clone();
        let exclusive = matches!(view, typing::View::ExclusiveListSlice);
        let mut value = self.raw_expression(syntax, Some(&raw), exclusive, true)?;
        if self.program.inhabited(&value.ty) {
            match view {
                typing::View::ExclusiveListSlice => {
                    let descriptor = self.own(value)?;
                    value = self.exclusive_list_view(descriptor, syntax.span)?;
                }
                typing::View::Borrow(depth) | typing::View::ListSlice(depth) => {
                    for _ in 0..depth {
                        value = self.dereference(value, syntax.span, false)?;
                    }
                    value = if matches!(view, typing::View::Borrow(_)) {
                        self.borrow_argument(value, false, syntax.span)?
                    } else {
                        self.shared_list_view(value, syntax.span)?
                    };
                }
            }
        }
        self.finish_expression(value, expected.filter(|_| required), reading, syntax.span)
    }

    fn raw_expression(
        &mut self,
        syntax: &ast::Expr,
        expected: Option<&Ty>,
        reading: bool,
        required: bool,
    ) -> Result<Expr> {
        self.live = self.flow.after[&syntax.span].clone();
        if self.typing.variant_value(syntax.span).is_some() {
            let checked = self.variant_value(syntax.span)?;
            return self.finish_expression(
                checked,
                expected.filter(|_| required),
                reading,
                syntax.span,
            );
        }
        if self.typing.function_value(syntax.span).is_some() {
            let checked = self.function_value(syntax.span)?;
            return self.finish_expression(
                checked,
                expected.filter(|_| required),
                reading,
                syntax.span,
            );
        }
        if matches!(
            syntax.kind,
            ast::ExprKind::Name(_) | ast::ExprKind::Bracket { .. }
        ) && self.typing.is_constructor(syntax.span)
        {
            let checked = self.construct(&[], syntax.span)?;
            return self.finish_expression(
                checked,
                expected.filter(|_| required),
                reading,
                syntax.span,
            );
        }
        // Keep field-chain recursion outside the large expression dispatcher's
        // debug stack frame, which would otherwise grow with every suffix.
        if let ast::ExprKind::Field(base, _) = &syntax.kind {
            let checked = self.field(syntax, base, reading)?;
            return self.finish_expression(
                checked,
                expected.filter(|_| required),
                reading,
                syntax.span,
            );
        }
        // Nested match bodies likewise must not retain the large dispatcher frame.
        let checked = if matches!(syntax.kind, ast::ExprKind::Match { .. }) {
            self.matching(syntax, expected, required)?
        } else {
            self.nonfield_expression(syntax, expected, reading, required)?
        };
        self.finish_expression(checked, expected.filter(|_| required), reading, syntax.span)
    }

    fn nonfield_expression(
        &mut self,
        syntax: &ast::Expr,
        expected: Option<&Ty>,
        reading: bool,
        required: bool,
    ) -> Result<Expr> {
        let span = syntax.span;
        let checked = match &syntax.kind {
            ast::ExprKind::Number(_) => self.numeric_literal(span),
            ast::ExprKind::Bool(value) => self.expression(Ty::Bool, ExprKind::Bool(*value), span),
            ast::ExprKind::Bytes(value) | ast::ExprKind::Text(value) => {
                self.static_view(self.typing.ty(span).clone(), value.clone(), span, None)
            }
            ast::ExprKind::Unit => self.expression(Ty::Unit, ExprKind::Unit, span),
            ast::ExprKind::ContextualCase(_) => self.construct(&[], span)?,
            ast::ExprKind::Pipe { input, stage, slot } => {
                self.pipe(input, stage, *slot, expected, (reading, required), span)?
            }
            ast::ExprKind::Name(_) if self.flow.capture_fields.contains_key(&span) => {
                let capture = self.flow.capture_fields[&span];
                let receiver = self.local_expression(0, span, false)?;
                let owner = self.dereference(receiver, span, false)?;
                let borrowed = capture.mode.borrowed();
                let mut value =
                    self.project_field(owner, capture.field, span, reading && !borrowed)?;
                if borrowed && self.program.inhabited(&value.ty) {
                    self.dereference(value, span, reading)?
                } else {
                    // An exclusive receiver for one capture does not make
                    // the other snapshots writable bindings.
                    if !capture.mode.writable()
                        && let Some(Place {
                            root: PlaceRoot::Through { access, .. },
                            ..
                        }) = &mut value.place
                    {
                        *access = Access::Shared;
                    }
                    value
                }
            }
            ast::ExprKind::Name(name) => {
                let id = self.flow.local(syntax).ok_or_else(|| {
                    Diagnostic::new(span, "N002", format!("unknown value {name}"))
                })?;
                self.local_expression(id, span, reading)?
            }
            ast::ExprKind::Borrow { exclusive, place } => {
                let value = self.expr_access(place, None, false)?;
                self.borrow_value(value, *exclusive, span)?
            }
            ast::ExprKind::Deref(inner) => {
                let value = self.expr(inner, None)?;
                if !self.program.inhabited(&value.ty) {
                    value
                } else {
                    self.dereference(value, span, reading)?
                }
            }
            ast::ExprKind::Move(inner) => {
                let inner = self.expr_context(inner, expected, true, required)?;
                let mut inner = inner;
                inner.span = span;
                self.force_move(inner)?
            }
            ast::ExprKind::Unary(operator, inner) => self.unary(*operator, inner, span)?,
            ast::ExprKind::Binary(operator, left, right) => {
                self.binary(*operator, left, right, span)?
            }
            ast::ExprKind::Field(..) => unreachable!("field access has a separate entry point"),
            ast::ExprKind::Call { callee, args, .. } => self.call(callee, args, span)?,
            ast::ExprKind::Bracket { base, arguments } if self.typing.indices.contains(&span) => {
                self.index(base, arguments, span, reading)?
            }
            ast::ExprKind::TypeForm(_) => unreachable!("type syntax rejected by lexical typing"),
            ast::ExprKind::Bracket { .. } => {
                return Err(Diagnostic::new(
                    span,
                    "T010",
                    "application needs a call or constructor",
                ));
            }
            ast::ExprKind::RepeatArray { value, .. } => {
                let ty = self.inference.ty(self.typing.ty(span));
                let expected = match &ty {
                    Ty::Array(item, _) => Some(item.as_ref()),
                    Ty::Never => None,
                    _ => unreachable!("checked array repetition"),
                };
                let value = self.expr(value, expected)?;
                if !self.program.inhabited(&value.ty) {
                    return Ok(value);
                }
                let value = self.own(value)?;
                self.expression(ty, ExprKind::RepeatArray(Box::new(value)), span)
            }
            ast::ExprKind::Record { .. }
            | ast::ExprKind::Tuple(_)
            | ast::ExprKind::Array(_)
            | ast::ExprKind::Closure(_) => {
                let mut variant = None;
                let (ty, fields): (Ty, Vec<(usize, &ast::Expr)>) = match &syntax.kind {
                    ast::ExprKind::Record { fields, .. } => {
                        let ty = if self.typing.is_constructor(span) {
                            let (tag, owner, payload) = self.constructor(span)?;
                            variant = Some((tag, owner));
                            payload.expect("checked named payload")
                        } else {
                            let facts = self.typing.type_use(span).clone();
                            self.admit_type_use(&facts)?;
                            self.inference.ty(&facts.application.ty)
                        };
                        (
                            ty,
                            self.typing
                                .record_fields(span)
                                .iter()
                                .copied()
                                .zip(fields.iter().map(|(_, value)| value))
                                .collect(),
                        )
                    }
                    ast::ExprKind::Tuple(items) | ast::ExprKind::Array(items) => (
                        self.inference.ty(self.typing.ty(span)),
                        items.iter().enumerate().collect(),
                    ),
                    ast::ExprKind::Closure(closure) => (
                        self.inference.ty(self.typing.ty(span)),
                        closure
                            .captures
                            .iter()
                            .zip((0..closure.captures.len()).rev())
                            .map(|(capture, field)| (field, &capture.initializer))
                            .collect(),
                    ),
                    _ => unreachable!("product construction"),
                };
                let base = self.active_arguments.len();
                let live_values = self.active_values.len();
                let mut indices = Vec::new();
                let mut values = Vec::new();
                let mut expected_fields = Vec::new();
                let mut stopped = false;
                let mut isolated = None;
                for (field, syntax) in fields {
                    if stopped && isolated.is_none() {
                        isolated = Some((self.hypothetical(), values.len()));
                    }
                    let field_ty = if ty == Ty::Never {
                        self.typing.ty(syntax.span).clone()
                    } else {
                        self.program.field_type(&ty, field)
                    };
                    let operand = self.prepare_product_field(syntax, &field_ty)?;
                    stopped |= !self.program.inhabited(&self.call_operand_type(&operand).0);
                    indices.push(field);
                    expected_fields.push(field_ty);
                    values.push(operand);
                }
                let mut values = self.unpack_call_operands(base, values);
                if let Some((scope, start)) = isolated {
                    self.finish_hypothetical_operands(
                        scope,
                        values[start..].iter_mut().map(|operand| &mut operand.value),
                        span,
                    )?;
                }
                if let Some(index) = values
                    .iter()
                    .position(|operand| !self.program.inhabited(&operand.value.ty))
                {
                    self.active_arguments.truncate(base);
                    self.active_values.truncate(live_values);
                    values.truncate(index + 1);
                    let terminal = values.pop().expect("diverging initializer").value;
                    self.expression(
                        Ty::Never,
                        ExprKind::Sequence {
                            prefix: values,
                            terminal: Box::new(terminal),
                        },
                        span,
                    )
                } else {
                    self.activate_product_operands(&mut values)?;
                    self.active_arguments.truncate(base);
                    self.active_values.truncate(live_values);
                    let mut borrowing = Borrowing::default();
                    let mut fields = Vec::new();
                    for ((field, operand), expected) in
                        indices.into_iter().zip(values).zip(expected_fields)
                    {
                        let operand = self.coerce_call_operand(operand, &expected)?;
                        borrowing.embed(Component::Field(field), &operand.value.borrowing);
                        fields.push((field, operand));
                    }
                    let mut value = if ty == Ty::Unit {
                        debug_assert!(fields.is_empty());
                        self.expression(ty, ExprKind::Unit, span)
                    } else {
                        self.expression(ty, ExprKind::Record { fields }, span)
                    };
                    value.borrowing = borrowing;
                    if let Some((tag, owner)) = variant {
                        self.wrap_variant(tag, owner, Some(Box::new(value)), span)
                    } else {
                        value
                    }
                }
            }
            ast::ExprKind::Try(inner) => {
                let mut inner = self.expr_context(inner, None, true, false)?;
                if !self.program.inhabited(&inner.ty) {
                    return Ok(inner);
                }
                // Sparse loaded sums need the same enclosing guard context as
                // constructors and match payloads before either edge projects.
                inner.borrowing = self.complete_projection(&inner.ty, inner.borrowing, span);
                let plan = self.typing.propagation(span);
                let residual = self.program.payload_type(&inner.ty, plan.residual);
                if let Some(error) = residual.as_ref().filter(|ty| self.program.inhabited(ty)) {
                    let error_borrowing = inner.borrowing.project(plan.residual.component());
                    let Ty::Result(_, target) = &self.program.signatures[self.function].result
                    else {
                        return Err(Diagnostic::new(
                            span,
                            "T001",
                            "? requires an enclosing Result with the same error type",
                        ));
                    };
                    if !self.compatible_contents(error, &error_borrowing, target, false) {
                        if self.program.contains_borrow(error)
                            && error.physical() == target.physical()
                        {
                            return Err(Diagnostic::new(
                                span,
                                "B003",
                                "error borrow does not satisfy the enclosing origin contract",
                            ));
                        }
                        return Err(Diagnostic::new(
                            span,
                            "T001",
                            "? requires an enclosing Result with the same error type",
                        ));
                    }
                    self.retain_origin_evidence(error, &error_borrowing, false);
                    if !self.inference.applications(
                        self.program,
                        error,
                        target,
                        false,
                        &self.program.signatures[self.function].bounds,
                    ) {
                        return Err(Diagnostic::new(
                            span,
                            "B003",
                            "error borrow does not satisfy the enclosing origin contract",
                        ));
                    }
                    self.validate_inference(span)?;
                }
                let success = self
                    .program
                    .payload_type(&inner.ty, plan.success)
                    .expect("checked success payload");
                let inner = self.own(inner)?;
                if residual.is_none_or(|ty| self.program.inhabited(&ty)) {
                    self.observe_propagation(&inner, plan.residual, span)?;
                }
                if let Some(witness) = inner.borrowing.discriminant(&[]) {
                    self.capabilities
                        .select_discriminant(witness, plan.success.number());
                }
                let borrowing = inner.borrowing.project(plan.success.component());
                let mut value = self.expression(
                    success,
                    ExprKind::Try {
                        operand: Box::new(inner),
                        plan,
                    },
                    span,
                );
                value.borrowing = borrowing;
                value
            }
            ast::ExprKind::If {
                condition,
                then_block,
                else_block,
            } => {
                let condition = self.check_bool_region(
                    condition,
                    "condition temporaries are destroyed before the selected branch",
                )?;
                if !self.program.inhabited(&condition.ty) {
                    for syntax in std::iter::once(then_block).chain(else_block.iter()) {
                        let isolated = self.hypothetical();
                        let mut body = self.block_context(syntax, expected, false)?;
                        self.finish_hypothetical(isolated, &mut body, syntax.span)?;
                    }
                    return Ok(condition);
                }
                let before = self.snapshot();
                let then_block = self.block_context(then_block, expected, required)?;
                let then_state = self.snapshot();
                self.restore(before.clone());
                let second_expected = expected.or_else(|| {
                    if then_block.ty == Ty::Never {
                        None
                    } else {
                        Some(&then_block.ty)
                    }
                });
                let else_block = else_block
                    .as_ref()
                    .map(|body| self.block_context(body, second_expected, required))
                    .transpose()?;
                let else_ty = else_block.as_ref().map_or(Ty::Unit, |body| body.ty.clone());
                let ty = unify(
                    &self.inference.ty(&then_block.ty),
                    &self.inference.ty(&else_ty),
                )
                .ok_or_else(|| self.mismatch(span, &else_ty, &then_block.ty))?;
                let mut paths = Vec::new();
                let mut values = Vec::new();
                if then_block.ty != Ty::Never {
                    paths.push(then_state);
                    values.push(then_block.tail.as_ref().map(|tail| &tail.borrowing));
                }
                if else_ty != Ty::Never {
                    paths.push(self.snapshot());
                    values.push(
                        else_block
                            .as_ref()
                            .and_then(|body| body.tail.as_ref())
                            .map(|tail| &tail.borrowing),
                    );
                }
                let borrowing = self.join(&before, &paths, span, &values, Some(&ty));
                let case_targets =
                    self.block_case_targets(&ty, std::iter::once(&then_block).chain(&else_block));
                let mut expression = self.expression(
                    ty,
                    ExprKind::If {
                        condition: Box::new(condition),
                        then_block,
                        else_block,
                    },
                    span,
                );
                expression.borrowing = borrowing;
                expression.case_targets = case_targets;
                expression
            }
            ast::ExprKind::Match { .. } => unreachable!("match dispatched separately"),
            ast::ExprKind::Loop { body, .. } => {
                self.check_unconditional_loop(span, body, expected, required)?
            }
            ast::ExprKind::For(body) | ast::ExprKind::Block(body) => {
                let body = self.block_context(body, expected, required)?;
                let slot = body.span;
                let case_targets = self.block_case_targets(&body.ty, [&body]);
                let mut value = self.expression(body.ty.clone(), ExprKind::Block(body), span);
                value.case_targets = case_targets;
                if let ExprKind::Block(body) = &value.kind
                    && let Some(tail) = &body.tail
                {
                    value.borrowing = tail.borrowing.clone();
                }
                self.complete_control_temporary(&mut value, slot);
                value
            }
        };
        Ok(checked)
    }

    fn local_expression(&mut self, id: usize, span: Span, reading: bool) -> Result<Expr> {
        let place = self.guard_views.get(&id).map_or_else(
            || Place {
                root: PlaceRoot::Local(id),
                fields: vec![],
            },
            |view| view.place.clone(),
        );
        if reading {
            self.available(&place, span)?;
            if self.program.copyable(&self.locals[id].ty) {
                self.conflict(&place, false, span)?;
            }
        }
        let mut value = self.expression(self.locals[id].ty.clone(), ExprKind::Local(id), span);
        if let Some(view) = self.guard_views.get(&id) {
            value.borrowing = view.borrowing.clone();
        } else {
            let state = &self.states[&id];
            value.borrowing = state.borrowing.clone();
            value.case_targets = state.case_targets.clone();
        }
        value.place = Some(place);
        Ok(value)
    }

    fn finish_expression(
        &mut self,
        mut checked: Expr,
        expected: Option<&Ty>,
        reading: bool,
        span: Span,
    ) -> Result<Expr> {
        self.live = self.flow.after[&span].clone();
        if !self.program.inhabited(&checked.ty) {
            self.require_type(&checked.ty, span)?;
            if let Some(expected) = expected {
                self.require_type(expected, span)?;
            }
            self.validate_inference(span)?;
            return Ok(checked);
        }
        if let ExprKind::Construct { tag, .. } = &checked.kind {
            let Component::Variant(tag) = tag.component() else {
                unreachable!("sum constructor")
            };
            checked.borrowing.presence.select(&[], tag);
            // Inactive payloads still have declared lifetimes. Preserve them
            // before alternative values merge, not only after projection.
            checked.borrowing = self.complete_projection(&checked.ty, checked.borrowing, span);
        }
        checked
            .borrowing
            .presence
            .complete(self.program, &checked.ty);
        if reading
            && !checked.borrowing.is_empty()
            && self
                .retained_places(checked.borrowing.positions().cloned())
                .iter()
                .any(|place| {
                    place
                        .local()
                        .is_some_and(|id| self.locals[id].depth > self.depth)
                })
        {
            return Err(Diagnostic::new(
                span,
                "B003",
                "view escapes the scope of its owner",
            ));
        }
        if reading {
            self.available_retained(checked.borrowing.positions().cloned(), span)?;
        }
        self.retain_origin_evidence(&checked.ty, &checked.borrowing, false);
        self.require_type(&checked.ty, span)?;
        self.validate_inference(span)?;
        let mut checked = if let Some(expected) = expected {
            self.coerce(checked, expected)?
        } else {
            checked
        };
        self.complete_value(&mut checked);
        if checked.is_value() {
            // Component ownership has moved into the completed value. Later
            // preparation or cleanup must not leave it unusable, even before projection.
            self.require_ready((&checked).into(), ir::Passing::Take)?;
        }
        Ok(checked)
    }
}

fn unify(a: &Ty, b: &Ty) -> Option<Ty> {
    if a == &Ty::Never {
        Some(b.clone())
    } else if b == &Ty::Never || a == b {
        Some(a.clone())
    } else {
        None
    }
}
