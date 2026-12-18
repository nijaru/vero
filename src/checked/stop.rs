//! Path-sensitive checking of the scoped Control callback protocol.
//!
//! A callback invocation creates an obligation, discharged by discriminating
//! its Control or forwarding it as a Control return. Checked interfaces are
//! compositional: a helper returning Control exposes the same obligation;
//! a helper returning void or Result[void, E] may hide a Stop, but can only
//! return successfully on that path. No caller inspects a specialized body.
use super::*;
use crate::diag::{Diagnostic, Result};
use CheckedExprKind as C;
use CheckedPatternKind as Pat;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
enum Value {
    #[default]
    Unknown,
    Bool(bool),
    Tag(VariantId),
    // Only the compiler-generated dispatch can read an exit slot.
    EmptyExit,
    Pending(Option<VariantId>),
    Visit(ExprId, VariantId),
}

impl Value {
    fn tag(self) -> Option<VariantId> {
        match self {
            Self::Tag(tag) | Self::Visit(_, tag) => Some(tag),
            Self::EmptyExit => Some(VariantId::None),
            Self::Pending(_) => Some(VariantId::Some),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
enum Phase {
    #[default]
    Ready,
    Unchecked(ExprId),
    Stopped,
}

#[derive(Clone, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
struct State {
    phase: Phase,
    unwinding_stop: bool,
    locals: BTreeMap<LocalId, Value>,
}

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
enum Flow {
    Value(Value),
    Exit(Exit, Value, Span),
}

type Paths = Vec<(State, Flow)>;

fn violation(span: Span, message: &str) -> Diagnostic {
    Diagnostic::invalid("V1012", message).at(span)
}

pub(super) struct StreamEffects {
    pub calls: BTreeMap<ExprId, bool>,
    pub resumes: BTreeSet<FnId>,
}

/// Return whether successful checking depended on a helper's stream
/// effect, which isn't part of the public cache summary.
pub(super) fn check(
    program: &CheckedProgram,
    stream_calls: &StreamEffects,
    visit_exits: &BTreeMap<FnId, BTreeSet<LocalId>>,
) -> Result<bool> {
    let checks_cleanup = Cell::new(false);
    let control = Type::Enum(program.builtins.control_enum, Vec::new());
    // Nested visitors are emitted before their enclosing visitor. Check
    // visitors with saved transfers first, then their named callers.
    let mut summaries = BTreeMap::new();
    let functions = (0..program.functions.len()).map(FnId);
    for id in visit_exits
        .keys()
        .copied()
        .chain(functions.filter(|id| !visit_exits.contains_key(id)))
    {
        let function = &program.functions[id.0];
        let callbacks = function
            .params
            .iter()
            .filter_map(|p| returns_control(&p.ty, &control).then_some(p.local))
            .collect::<BTreeSet<_>>();
        if callbacks.is_empty() || function.is_builtin {
            continue;
        }
        let checker = Protocol {
            body_span: function.body.span,
            program,
            stream_calls,
            checks_cleanup: &checks_cleanup,
            callbacks: RefCell::new(callbacks),
            slots: visit_exits.get(&id),
            summaries: &summaries,
            control: &control,
            more: VariantId::Enum(program.builtins.control_enum, 0),
            stop: VariantId::Enum(program.builtins.control_enum, 1),
        };
        let mut outcomes = BTreeSet::new();
        for (state, flow) in checker.block(&function.body, State::default())? {
            let (exit, value, span) = match flow {
                Flow::Value(value) => (
                    function.body.exit.unwrap_or(Exit::Return),
                    value,
                    function.body.span,
                ),
                Flow::Exit(exit, value, span) => (exit, value, span),
            };
            if let Some(slots) = checker.slots
                && state.phase == Phase::Stopped
            {
                // A local break publishes no slot. A nonlocal exit publishes
                // exactly one, before returning Stop to the producer.
                outcomes.insert(slots.iter().find_map(|slot| {
                    let value @ Value::Pending(_) = *state.locals.get(slot)? else {
                        return None;
                    };
                    Some((*slot, value))
                }));
            }
            checker.finish(function, state, exit, value, span)?;
        }
        if let Some(slots) = checker.slots {
            let captures = function
                .params
                .iter()
                .enumerate()
                .filter_map(|(i, p)| slots.contains(&p.local).then_some((i, p.local)))
                .collect();
            summaries.insert(id, StopExits { captures, outcomes });
        }
    }
    Ok(checks_cleanup.get())
}

fn returns_control(ty: &Type, control: &Type) -> bool {
    match ty {
        Type::Callable(sig) | Type::FnPointer(sig) => &sig.result == control,
        Type::Closure(shape) => &shape.signature.result == control,
        _ => ty
            .boxed_callable()
            .is_some_and(|sig| &sig.result == control),
    }
}

struct StopExits {
    captures: Vec<(usize, LocalId)>,
    outcomes: BTreeSet<Option<(LocalId, Value)>>,
}

impl StopExits {
    // Reconstruct only the compiler's saved transfer, never the visitor's
    // other mutations. Each possible stop resumes its own dispatch path.
    fn resume(&self, captures: &[Capture], state: &State, success: Value) -> Paths {
        self.outcomes
            .iter()
            .map(|outcome| {
                let mut stop = state.clone();
                for &(index, slot) in &self.captures {
                    let place = captures[index].value.place().expect("exit slot capture");
                    let saved = match *outcome {
                        Some((selected, value)) if selected == slot => value,
                        _ => Value::EmptyExit,
                    };
                    stop.locals.insert(place.root, saved);
                }
                (stop, Flow::Value(success))
            })
            .collect()
    }
}

impl State {
    fn dispatches_exit(&self, expr: &CheckedExpr) -> bool {
        let C::If(cond, ..) = &expr.kind else {
            return false;
        };
        let CheckedCondition::Let(_, read) = cond.as_ref() else {
            return false;
        };
        read.place().is_some_and(|p| {
            matches!(
                self.locals.get(&p.root),
                Some(Value::EmptyExit | Value::Pending(_))
            )
        })
    }
}

struct Protocol<'a> {
    body_span: Span,
    slots: Option<&'a BTreeSet<LocalId>>,
    summaries: &'a BTreeMap<FnId, StopExits>,
    program: &'a CheckedProgram,
    stream_calls: &'a StreamEffects,
    checks_cleanup: &'a Cell<bool>,
    // A scoped let has one initializer and a unique LocalId. Its protocol
    // identity, unlike a visit result, is invariant across paths and calls.
    callbacks: RefCell<BTreeSet<LocalId>>,
    control: &'a Type,
    more: VariantId,
    stop: VariantId,
}

impl Protocol<'_> {
    fn finish(
        &self,
        f: &CheckedFunction,
        state: State,
        exit: Exit,
        value: Value,
        span: Span,
    ) -> Result<()> {
        let ret = f.call_type();
        if let Phase::Unchecked(pending) = state.phase {
            if ret == *self.control
                && matches!(exit, Exit::Return)
                && matches!(value, Value::Visit(id, _) if pending == id)
            {
                return Ok(());
            }
            return Err(violation(
                span,
                "visit result must be checked or forwarded as Control",
            ));
        }
        if state.phase == Phase::Stopped {
            let success = match (&ret, exit) {
                (Type::Void, Exit::Return) => true,
                (Type::Result { ok, .. }, Exit::ReturnOk) => **ok == Type::Void,
                (Type::Result { ok, .. }, Exit::Return) => {
                    **ok == Type::Void && value.tag() == Some(VariantId::Ok)
                }
                (ty, Exit::Return) if ty == self.control => value.tag() == Some(self.stop),
                _ => false,
            };
            if !success {
                return Err(violation(
                    span,
                    "after .Stop, return successful void or forward .Stop",
                ));
            }
        }
        Ok(())
    }

    fn check_cleanup_call(&self, state: &State, expr: &CheckedExpr) -> Result<()> {
        // An unchecked Control may be on its way to the caller while
        // deferred operations run. It can still be Stop.
        if (state.unwinding_stop || matches!(state.phase, Phase::Unchecked(_)))
            && let Some(advances) = self.stream_calls.calls.get(&expr.id)
        {
            self.checks_cleanup.set(true);
            if *advances {
                if matches!(state.phase, Phase::Unchecked(_)) {
                    return self.before_step(state, expr.span);
                }
                return Err(violation(
                    expr.span,
                    "cleanup may advance a stream after .Stop",
                ));
            }
        }
        Ok(())
    }

    fn before_step(&self, state: &State, span: Span) -> Result<()> {
        match state.phase {
            Phase::Ready => Ok(()),
            Phase::Unchecked(_) => Err(violation(
                span,
                "check the visit result before another visit or fallible step",
            )),
            Phase::Stopped => Err(violation(span, "cannot call another operation after .Stop")),
        }
    }

    fn observe(&self, state: &mut State, value: Value) {
        if let Value::Visit(id, tag) = value
            && state.phase == Phase::Unchecked(id)
        {
            state.phase = if tag == self.stop {
                Phase::Stopped
            } else {
                Phase::Ready
            };
            // ExprIds are reused on backedges. An earlier value cannot check
            // the obligation from a later invocation of the same call site.
            for value in state.locals.values_mut() {
                if let Value::Visit(prior, tag) = *value
                    && prior == id
                {
                    *value = Value::Tag(tag);
                }
            }
        }
    }

    fn value(state: State, value: Value) -> Paths {
        vec![(state, Flow::Value(value))]
    }

    fn then(&self, paths: Paths, f: impl Fn(State, Value) -> Result<Paths>) -> Result<Paths> {
        let mut out = Vec::new();
        for (state, flow) in paths {
            match flow {
                Flow::Value(value) => out.extend(f(state, value)?),
                Flow::Exit(..) => out.push((state, flow)),
            }
        }
        // Join at expression boundaries too: independent field or argument
        // choices can otherwise multiply identical paths before a statement ends.
        // Compare the whole flow, including More vs Stop and exit sites.
        // A two-way branch needs no set or state clones.
        out.dedup();
        if out.len() > 2 {
            let mut seen = BTreeSet::new();
            out.retain(|path| seen.insert(path.clone()));
        }
        if out.len() > 4096 {
            return Err(violation(
                self.body_span,
                "visit protocol analysis exceeded its path limit",
            ));
        }
        Ok(out)
    }

    fn discard(&self, state: &State, value: Value, span: Span) -> Result<()> {
        if matches!(value, Value::Visit(id, _) if state.phase == Phase::Unchecked(id)) {
            return Err(violation(span, "visit result cannot be ignored"));
        }
        Ok(())
    }

    fn block(&self, block: &CheckedBlock, state: State) -> Result<Paths> {
        let mut live = Self::value(state, Value::Unknown);
        let mut done = Vec::new();
        let mut defers = Vec::new();
        let mut bindings = BTreeSet::new();
        for stmt in &block.statements {
            if live.is_empty() {
                break;
            }
            if let CheckedStmt::Defer(_, expr) = stmt {
                if live
                    .iter()
                    .any(|(s, _)| s.phase == Phase::Stopped && !s.unwinding_stop)
                {
                    return Err(violation(
                        expr.span,
                        "cannot register new cleanup after .Stop",
                    ));
                }
                defers.push(expr);
                continue;
            }
            if let CheckedStmt::Bind { pattern, .. } = stmt {
                Self::bindings(pattern, &mut bindings);
            }
            let paths = self.then(live, |s, _| self.stmt(stmt, s))?;
            live = Vec::new();
            for (state, flow) in paths {
                match flow {
                    Flow::Value(_) => live.push((state, flow)),
                    Flow::Exit(..) => done.extend(self.cleanup(state, flow, &defers, &bindings)?),
                }
            }
        }
        let paths = self.then(live, |s, _| {
            block.tail.as_ref().map_or_else(
                || Ok(Self::value(s.clone(), Value::Unknown)),
                |tail| self.expr(tail, s.clone()),
            )
        })?;
        for (state, flow) in paths {
            done.extend(self.cleanup(state, flow, &defers, &bindings)?);
        }
        Ok(done)
    }

    fn cleanup(
        &self,
        state: State,
        flow: Flow,
        defers: &[&CheckedExpr],
        bindings: &BTreeSet<LocalId>,
    ) -> Result<Paths> {
        // A previously registered defer may finish an existing Stop.
        // If the defer itself observes Stop, its remaining statements are
        // producer work, not cleanup registered before that observation.
        let previous = state.unwinding_stop;
        let mut paths = Self::value(state, Value::Unknown);
        for defer in defers.iter().rev() {
            paths = self.then(paths, |mut s, _| {
                s.unwinding_stop = s.phase == Phase::Stopped;
                self.expr(defer, s)
            })?;
        }
        for (state, current) in &mut paths {
            state.unwinding_stop = previous;
            if matches!(current, Flow::Value(_)) {
                *current = flow;
            }
            for id in bindings {
                state.locals.remove(id);
            }
        }
        Ok(paths)
    }

    fn bindings(pattern: &CheckedPattern, out: &mut BTreeSet<LocalId>) {
        match &pattern.kind {
            Pat::Bind(id) => {
                out.insert(*id);
            }
            Pat::Tuple(parts) => parts.iter().for_each(|p| Self::bindings(p, out)),
            Pat::Variant(_, fields) | Pat::Record(_, fields) => {
                fields.iter().for_each(|(_, p)| Self::bindings(p, out))
            }
            _ => {}
        }
    }

    fn pattern(
        &self,
        pattern: &CheckedPattern,
        value: Value,
        mut state: State,
    ) -> (Option<State>, Option<State>) {
        match pattern.kind {
            Pat::Bind(id) => {
                state.locals.insert(id, value);
                (Some(state), None)
            }
            Pat::Wildcard => (Some(state), None),
            Pat::Variant(tag, ref fields) => {
                if matches!(tag, VariantId::Enum(..)) {
                    self.observe(&mut state, value);
                }
                let actual = value.tag();
                let matched = actual.is_none_or(|v| v == tag);
                let mut yes = state.clone();
                let mut binds = BTreeSet::new();
                Self::bindings(pattern, &mut binds);
                for id in binds {
                    yes.locals.remove(&id);
                }
                // Dispatch binds the saved payload, not the Stop returned to
                // the producer. In particular, return .More must stay .More.
                if let Value::Pending(Some(payload)) = value
                    && let [(0, field)] = fields.as_slice()
                    && let Pat::Bind(id) = field.kind
                {
                    yes.locals.insert(id, Value::Tag(payload));
                }
                let refutable = fields.iter().any(|(_, p)| !irrefutable(p));
                (
                    matched.then_some(yes),
                    (actual != Some(tag) || refutable).then_some(state),
                )
            }
            _ => {
                let mut yes = state.clone();
                let mut binds = BTreeSet::new();
                Self::bindings(pattern, &mut binds);
                for id in binds {
                    yes.locals.remove(&id);
                }
                (Some(yes), (!irrefutable(pattern)).then_some(state))
            }
        }
    }

    fn stmt(&self, stmt: &CheckedStmt, state: State) -> Result<Paths> {
        if let CheckedStmt::Bind { pattern, value, .. } = stmt
            && let Pat::Bind(id) = pattern.kind
            && value.is_scoped_closure_literal()
            && let Some(captures) = self.adapter(value)
        {
            if state.phase == Phase::Stopped && !state.unwinding_stop {
                return Err(violation(value.span, "cannot form an adapter after .Stop"));
            }
            if !returns_control(&value.ty, self.control) {
                return Err(violation(
                    value.span,
                    "a named visit adapter must return Control",
                ));
            }
            self.callbacks.borrow_mut().insert(id);
            return self.captures(captures, state);
        }
        match stmt {
            CheckedStmt::Bind {
                pattern,
                value,
                otherwise,
            } => self.then(self.expr(value, state)?, |s, v| {
                if matches!(pattern.kind, Pat::Wildcard) {
                    self.discard(&s, v, value.span)?;
                }
                let (yes, no) = self.pattern(pattern, v, s);
                let mut paths = Vec::new();
                if let Some(s) = yes {
                    paths.extend(Self::value(s, Value::Unknown));
                }
                if let (Some(s), Some(b)) = (no, otherwise) {
                    paths.extend(self.block(b, s)?);
                }
                Ok(paths)
            }),
            CheckedStmt::Assign { place, value, .. }
                if self.slots.is_some_and(|slots| slots.contains(&place.root)) =>
            {
                // route_exit publishes exactly one Some(payload) before the
                // visitor unwinds. Evaluate the payload under the usual rules.
                let C::Variant(VariantId::Some, fields) = &value.kind else {
                    unreachable!("exit slot publication")
                };
                self.then(self.expr(&fields[0].1, state)?, |mut s, payload| {
                    s.locals.insert(place.root, Value::Pending(payload.tag()));
                    Ok(Self::value(s, Value::Unknown))
                })
            }
            CheckedStmt::Assign { place, op, value } => {
                self.then(self.expr(value, state)?, |s, v| {
                    self.then(self.indices(place, s)?, |mut s, _| {
                        if s.phase == Phase::Stopped && !s.unwinding_stop {
                            return Err(violation(place.span, "cannot assign after .Stop"));
                        }
                        if place.projections.is_empty() && op.is_none() {
                            s.locals.insert(place.root, v);
                        } else {
                            s.locals.remove(&place.root);
                        }
                        Ok(Self::value(s, Value::Unknown))
                    })
                })
            }
            CheckedStmt::Expression(expr)
            | CheckedStmt::Yield(expr)
            | CheckedStmt::YieldIfPresent(expr) => self.then(self.expr(expr, state)?, |s, v| {
                self.discard(&s, v, expr.span)?;
                Ok(Self::value(s, Value::Unknown))
            }),
            CheckedStmt::Defer(..) => unreachable!(),
        }
    }

    fn indices(&self, place: &CheckedPlace, state: State) -> Result<Paths> {
        let mut paths = Self::value(state, Value::Unknown);
        for part in &place.projections {
            if let Projection::Index(expr) = part {
                paths = self.then(paths, |s, _| self.expr(expr, s))?;
            }
        }
        Ok(paths)
    }

    fn sequence<'a>(
        &self,
        exprs: impl IntoIterator<Item = &'a CheckedExpr>,
        state: State,
    ) -> Result<Paths> {
        let mut paths = Self::value(state, Value::Unknown);
        for expr in exprs {
            paths = self.then(paths, |s, _| self.expr(expr, s))?;
        }
        Ok(paths)
    }

    fn condition(
        &self,
        condition: &CheckedCondition,
        state: State,
        yes: impl Fn(State) -> Result<Paths>,
        no: impl Fn(State) -> Result<Paths>,
    ) -> Result<Paths> {
        let value = match condition {
            CheckedCondition::Value(e) | CheckedCondition::Let(_, e) => e,
            CheckedCondition::Comptime(_) => {
                let mut paths = yes(state.clone())?;
                paths.extend(no(state)?);
                return Ok(paths);
            }
        };
        self.then(self.expr(value, state)?, |s, v| {
            let (hit, miss) = match condition {
                CheckedCondition::Value(_) => (
                    (v != Value::Bool(false)).then_some(s.clone()),
                    (v != Value::Bool(true)).then_some(s),
                ),
                CheckedCondition::Let(p, _) => self.pattern(p, v, s),
                CheckedCondition::Comptime(_) => unreachable!(),
            };
            let mut paths = Vec::new();
            if let Some(s) = hit {
                paths.extend(yes(s)?);
            }
            if let Some(s) = miss {
                paths.extend(no(s)?);
            }
            Ok(paths)
        })
    }

    fn arms(&self, arms: &[CheckedArm], state: State, value: Value) -> Result<Paths> {
        let Some((arm, remaining)) = arms.split_first() else {
            return Ok(Vec::new());
        };
        let (hit, miss) = self.pattern(&arm.pattern, value, state);
        let mut paths = Vec::new();
        if let Some(s) = hit {
            if let Some(guard) = &arm.guard {
                paths.extend(self.then(self.expr(guard, s)?, |s, v| {
                    let mut paths = Vec::new();
                    if v != Value::Bool(false) {
                        paths.extend(self.expr(&arm.body, s.clone())?);
                    }
                    if v != Value::Bool(true) {
                        paths.extend(self.arms(remaining, s, value)?);
                    }
                    Ok(paths)
                })?);
            } else {
                paths.extend(self.expr(&arm.body, s)?);
            }
        }
        if let Some(s) = miss {
            paths.extend(self.arms(remaining, s, value)?);
        }
        Ok(paths)
    }

    fn iteration(
        &self,
        id: LoopId,
        head: &CheckedLoopHead,
        body: &CheckedBlock,
        state: State,
        span: Span,
    ) -> Result<Paths> {
        let startup = if let CheckedLoopHead::For(_, source) = head {
            self.expr(source, state)?
        } else {
            Self::value(state, Value::Unknown)
        };
        let mut done = Vec::new();
        let mut queue = VecDeque::new();
        let mut seen = BTreeSet::new();
        for (s, f) in startup {
            match f {
                Flow::Value(_) => queue.push_back(s),
                Flow::Exit(..) => done.push((s, f)),
            }
        }
        while let Some(s) = queue.pop_front() {
            if s.phase == Phase::Stopped && !s.unwinding_stop {
                return Err(violation(span, "cannot advance a loop after .Stop"));
            }
            if !seen.insert(s.clone()) {
                continue;
            }
            if seen.len() > 4096 {
                return Err(violation(
                    span,
                    "visit protocol analysis exceeded its loop limit",
                ));
            }
            // Mark the iteration-miss edge as a local break so it is not a backedge.
            let miss = |state| {
                Ok(vec![(
                    state,
                    Flow::Exit(Exit::Break(id), Value::Unknown, span),
                )])
            };
            let paths = match head {
                CheckedLoopHead::Loop => self.block(body, s)?,
                CheckedLoopHead::While(cond) => {
                    self.condition(cond, s, |s| self.block(body, s), miss)?
                }
                CheckedLoopHead::For(..) | CheckedLoopHead::ComptimeFor(..) => {
                    let mut paths = miss(s.clone())?;
                    paths.extend(self.block(body, s)?);
                    paths
                }
                CheckedLoopHead::Expanded(_) => unreachable!("expansion follows checking"),
            };
            for (s, flow) in paths {
                match flow {
                    Flow::Value(_) => queue.push_back(s),
                    Flow::Exit(Exit::Continue(target), _, _) if target == id => queue.push_back(s),
                    Flow::Exit(Exit::Break(target), value, _) if target == id => {
                        done.push((s, Flow::Value(value)))
                    }
                    _ => done.push((s, flow)),
                }
            }
        }
        Ok(done)
    }

    fn protocol_place(&self, expr: &CheckedExpr) -> bool {
        expr.place()
            .is_some_and(|p| p.projections.is_empty() && self.callbacks.borrow().contains(&p.root))
    }

    fn adapter<'a>(&self, expr: &'a CheckedExpr) -> Option<&'a [Capture]> {
        match &expr.kind {
            C::Closure(captures) if captures.iter().any(|c| self.protocol_place(&c.value)) => {
                Some(captures)
            }
            _ => None,
        }
    }

    // A literal adapter has its own checked function: its captured visit is
    // a parameter, so finish() requires Stop to cross that boundary. Only
    // lend it where the receiving declaration also checks Control, not
    // where an unconstrained result happens to specialize to Control.
    fn checks_visit(&self, target: &CallTarget, arg: &CheckedArgument) -> bool {
        let params = match target {
            CallTarget::Function(id, _) => &self.program.functions[id.0].params,
            CallTarget::TraitMethod {
                trait_id,
                method_index,
                ..
            } => &self.program.traits[trait_id.0].methods[*method_index].params,
            _ => return false,
        };
        params
            .get(arg.parameter)
            .is_some_and(|p| returns_control(&p.ty, self.control))
            && returns_control(&arg.value.ty, self.control)
    }

    fn captures(&self, captures: &[Capture], state: State) -> Result<Paths> {
        self.then(
            self.sequence(captures.iter().map(|c| &c.value), state)?,
            |mut s, _| {
                // A visit can change a captured guard before the next decision.
                for capture in captures {
                    if capture.formation == Acquisition::Mut
                        && let Some(p) = capture.value.place()
                    {
                        s.locals.remove(&p.root);
                    }
                }
                Ok(Self::value(s, Value::Unknown))
            },
        )
    }

    fn call(
        &self,
        expr: &CheckedExpr,
        target: &CallTarget,
        args: &[CheckedArgument],
        state: State,
    ) -> Result<Paths> {
        if matches!(target, CallTarget::TraitMethod { trait_id, .. } if *trait_id == self.program.builtins.equal_trait)
            && args.len() == 2
            && args.iter().all(|a| &a.value.ty == self.control)
        {
            return self.then(self.expr(&args[0].value, state)?, |s, lhs| {
                self.then(self.expr(&args[1].value, s)?, |mut s, rhs| {
                    // Comparing two copies of the same unhandled result does
                    // not discriminate it.
                    if matches!((lhs, rhs), (Value::Visit(a, _), Value::Visit(b, _)) if a == b) {
                        return Ok(Self::value(s, Value::Bool(true)));
                    }
                    if let (Some(a), Some(b)) = (lhs.tag(), rhs.tag()) {
                        self.observe(&mut s, lhs);
                        self.observe(&mut s, rhs);
                        Ok(Self::value(s, Value::Bool(a == b)))
                    } else {
                        Ok(Self::value(s, Value::Unknown))
                    }
                })
            });
        }
        let callee = match target {
            CallTarget::Callable { callee, .. } => Some(callee.as_ref()),
            _ => None,
        };
        let direct = callee.is_some_and(|e| self.protocol_place(e));
        let mut forwarded = false;
        let mut dispatch = None;
        let mut paths = self.sequence(callee, state)?;
        for arg in args {
            let adapter = self.adapter(&arg.value);
            if adapter.is_some() || self.protocol_place(&arg.value) {
                if !self.checks_visit(target, arg) {
                    return Err(violation(
                        arg.value.span,
                        "forward visit only to a parameter declared to return Control",
                    ));
                }
                forwarded = true;
                if let (Some(captures), Type::Closure(shape)) = (adapter, &arg.value.ty)
                    && let Some(summary) = self.summaries.get(&shape.function)
                {
                    dispatch = Some((captures, summary));
                }
            }
            paths = self.then(paths, |s, _| match adapter {
                Some(captures) => self.captures(captures, s),
                None => self.expr(&arg.value, s),
            })?;
        }
        let traversal = direct
            || forwarded
            || args
                .iter()
                .any(|a| returns_control(&a.value.ty, self.control));
        let fallible = matches!(&expr.ty, Type::Result { err, .. } if **err != Type::Never);
        self.then(paths, |mut s, _| {
            self.check_cleanup_call(&s, expr)?;
            if traversal || fallible || (s.phase == Phase::Stopped && !s.unwinding_stop) {
                self.before_step(&s, expr.span)?;
            }
            for arg in args {
                if matches!(arg.acquisition, Acquisition::Mut | Acquisition::MutSpan)
                    && let Some(place) = arg.value.place() { s.locals.remove(&place.root); }
            }
            if direct || (forwarded && &expr.ty == self.control) {
                s.phase = Phase::Unchecked(expr.id);
                let mut paths = Self::value(s.clone(), Value::Visit(expr.id, self.more));
                paths.extend(Self::value(s, Value::Visit(expr.id, self.stop)));
                return Ok(paths);
            }
            if forwarded {
                let success = match &expr.ty {
                    Type::Void => Value::Unknown,
                    Type::Result { ok, .. } if **ok == Type::Void => Value::Tag(VariantId::Ok),
                    _ => return Err(violation(expr.span, "helper receiving visit must return Control or successful void after .Stop")),
                };
                let mut paths = Self::value(s.clone(), success);
                if success != Value::Unknown {
                    paths.extend(Self::value(s.clone(), Value::Tag(VariantId::Err)));
                }
                s.phase = Phase::Stopped;
                if let Some((captures, summary)) = dispatch {
                    paths.extend(summary.resume(captures, &s, success));
                } else {
                    paths.extend(Self::value(s, success));
                }
                return Ok(paths);
            }
            Ok(Self::value(s, Value::Unknown))
        })
    }

    fn expr(&self, expr: &CheckedExpr, state: State) -> Result<Paths> {
        // Only unwind, complete a successful return, or forward the stop.
        // In particular a nonfallible helper can still advance the producer.
        if state.phase == Phase::Stopped
            && !state.unwinding_stop
            && !state.dispatches_exit(expr)
            && !matches!(
                &expr.kind,
                C::Block(_)
                    | C::Transfer { .. }
                    | C::Variant(..)
                    | C::Tuple(_)
                    | C::Place(_)
                    | C::Const(_)
            )
        {
            return Err(violation(
                expr.span,
                "terminate successfully or forward .Stop immediately after .Stop",
            ));
        }
        match &expr.kind {
            C::Literal(Constant::Bool(value)) => Ok(Self::value(state, Value::Bool(*value))),
            C::Place(p) => self.then(self.indices(p, state)?, |s, _| {
                let value = if p.projections.is_empty() {
                    s.locals.get(&p.root).copied().unwrap_or_default()
                } else {
                    Value::Unknown
                };
                Ok(Self::value(s, value))
            }),
            C::Variant(tag, fields) => self.then(
                self.sequence(fields.iter().map(|(_, e)| e), state)?,
                |s, _| Ok(Self::value(s, Value::Tag(*tag))),
            ),
            C::Record(_, fields) => self.sequence(fields.iter().map(|(_, e)| e), state),
            C::Block(block) | C::Traversal(block) => self.block(block, state),
            C::Scope { deadline, body, .. } => self.then(
                self.sequence(deadline.iter().map(Box::as_ref), state)?,
                |s, _| self.block(body, s),
            ),
            C::Spawn {
                registrar, task, ..
            } => self.sequence([registrar.as_ref(), task.as_ref()], state),
            C::Tuple(items) | C::Array(items) => self.then(self.sequence(items, state)?, |s, _| {
                Ok(Self::value(s, Value::Unknown))
            }),
            C::Repeat(value, _) => self.then(self.expr(value, state)?, |s, _| {
                Ok(Self::value(s, Value::Unknown))
            }),
            C::Project(base, part) => self.then(self.expr(base, state)?, |s, _| match part {
                Projection::Index(index) => self.then(self.expr(index, s)?, |s, _| {
                    Ok(Self::value(s, Value::Unknown))
                }),
                _ => Ok(Self::value(s, Value::Unknown)),
            }),
            C::Closure(captures) => {
                if self.adapter(expr).is_some() {
                    return Err(violation(
                        expr.span,
                        "pass visit directly or use a scoped adapter returning Control",
                    ));
                }
                self.captures(captures, state)
            }
            C::Call(target, args) => self.call(expr, target, args, state),
            C::Unary(op, value) => self.then(self.expr(value, state)?, |s, v| {
                Ok(Self::value(
                    s,
                    match (op, v) {
                        (UnaryOp::Not, Value::Bool(b)) => Value::Bool(!b),
                        _ => Value::Unknown,
                    },
                ))
            }),
            C::Binary(op, left, right) => self.then(self.expr(left, state)?, |s, lhs| {
                let and = *op == BinaryOp::And;
                let short = and || *op == BinaryOp::Or;
                let mut paths = Vec::new();
                if short && lhs != Value::Bool(and) {
                    paths.extend(Self::value(s.clone(), Value::Bool(!and)));
                }
                if !short || lhs != Value::Bool(!and) {
                    paths.extend(self.then(self.expr(right, s)?, |s, v| {
                        Ok(Self::value(s, if short { v } else { Value::Unknown }))
                    })?);
                }
                Ok(paths)
            }),
            C::Range { start, end, .. } => {
                self.sequence(start.iter().chain(end).map(Box::as_ref), state)
            }
            C::If(cond, body, otherwise, _) => self.condition(
                cond,
                state,
                |s| self.block(body, s),
                |s| {
                    if let Some(otherwise) = otherwise {
                        self.expr(otherwise, s)
                    } else {
                        Ok(Self::value(s, Value::Unknown))
                    }
                },
            ),
            C::Match(value, arms) => {
                self.then(self.expr(value, state)?, |s, v| self.arms(arms, s, v))
            }
            C::Catch(value, handler) => self.then(self.expr(value, state)?, |s, v| {
                let mut paths = Vec::new();
                if v.tag() != Some(VariantId::Err) {
                    paths.extend(Self::value(s.clone(), Value::Unknown));
                }
                if v.tag() != Some(VariantId::Ok) {
                    paths.extend(self.arms(std::slice::from_ref(handler), s, Value::Unknown)?);
                }
                Ok(paths)
            }),
            C::Coalesce(value, other) | C::ReportOrReturn(value, other) => {
                self.then(self.expr(value, state)?, |s, v| {
                    let mut paths = Vec::new();
                    let (present, absent) = if matches!(value.ty, Type::Option(_)) {
                        (VariantId::Some, VariantId::None)
                    } else {
                        (VariantId::Ok, VariantId::Err)
                    };
                    if v.tag() != Some(absent) {
                        paths.extend(Self::value(s.clone(), Value::Unknown));
                    }
                    if v.tag() != Some(present) {
                        paths.extend(self.expr(other, s)?);
                    }
                    Ok(paths)
                })
            }
            C::Propagate { value, failure, .. } => self.then(self.expr(value, state)?, |s, v| {
                let mut paths = Vec::new();
                let (ok, err) = if matches!(value.ty, Type::Option(_)) {
                    (VariantId::Some, VariantId::None)
                } else {
                    (VariantId::Ok, VariantId::Err)
                };
                if v.tag() != Some(err) {
                    paths.extend(Self::value(s.clone(), Value::Unknown));
                }
                if let Some(exit) = failure
                    && v.tag() != Some(ok)
                {
                    self.before_step(&s, expr.span)?;
                    paths.push((s, Flow::Exit(*exit, Value::Unknown, expr.span)));
                }
                Ok(paths)
            }),
            C::Transfer { exit, value, .. } => {
                let paths = if let Some(value) = value {
                    self.expr(value, state)?
                } else {
                    Self::value(state, Value::Unknown)
                };
                self.then(paths, |s, v| {
                    if *exit == Exit::Fail {
                        self.before_step(&s, expr.span)?;
                    }
                    Ok(vec![(s, Flow::Exit(*exit, v, expr.span))])
                })
            }
            C::Loop(id, head, body, _) => self.iteration(*id, head, body, state, expr.span),
            C::WithProjection {
                accessor,
                args,
                body,
                otherwise,
                ..
            } => {
                if args.iter().any(|arg| self.protocol_place(&arg.value)) {
                    return Err(violation(
                        expr.span,
                        "pass visit directly to helpers so its Stop contract is preserved",
                    ));
                }
                self.then(
                    self.sequence(args.iter().map(|a| &a.value), state)?,
                    |s, _| {
                        self.check_cleanup_call(&s, expr)?;
                        let mut paths = self.block(body, s.clone())?;
                        // Resume before forwarding a pending Control as well as
                        // on an observed Stop. A miss never ran the caller body.
                        if paths.iter().any(|(state, _)| state.phase != Phase::Ready) {
                            self.checks_cleanup.set(true);
                            if self.stream_calls.resumes.contains(accessor) {
                                return Err(violation(
                                    expr.span,
                                    "accessor cleanup may advance a stream after .Stop",
                                ));
                            }
                        }
                        // Only conditional accessors have a path around the caller body.
                        if self.program.functions[accessor.0]
                            .accessor
                            .as_ref()
                            .unwrap()
                            .always
                        {
                            return Ok(paths);
                        }
                        if let Some(otherwise) = otherwise {
                            paths.extend(self.expr(otherwise, s)?);
                        } else {
                            paths.extend(Self::value(s, Value::Unknown));
                        }
                        Ok(paths)
                    },
                )
            }
            // Leaf values have no nested effects. List every remaining kind so
            // adding a composite expression cannot silently bypass this analysis.
            C::Literal(_)
            | C::Const(_)
            | C::ConstParam(_)
            | C::ConstValue(_)
            | C::FunctionAddress(..) => Ok(Self::value(state, Value::Unknown)),
        }
    }
}

fn irrefutable(p: &CheckedPattern) -> bool {
    match &p.kind {
        Pat::Bind(_) | Pat::Wildcard => true,
        Pat::Tuple(parts) => parts.iter().all(irrefutable),
        Pat::Record(_, fields) => fields.iter().all(|(_, p)| irrefutable(p)),
        _ => false,
    }
}
