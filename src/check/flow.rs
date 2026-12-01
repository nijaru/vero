//! Resolve lexical bindings once, then compute liveness at evaluation points.
//! Call loans are separate: an evaluated argument remains borrowed until its call.
use crate::ast::{self, ExprKind, StmtKind};
use crate::source::{Diagnostic, Result, Span};
use std::collections::{BTreeMap, BTreeSet};

mod live;
use crate::ir::borrowing::Component;
pub(super) use live::Live;

#[derive(Clone)]
pub(super) struct LocalPlace {
    pub local: usize,
    pub fields: Vec<Component>,
}

pub(super) struct Declaration {
    pub name: String,
    pub mutable: bool,
    pub depth: usize,
    pub site: Span,
}

#[derive(Default)]
pub(super) struct Flow {
    stopped: BTreeSet<Span>,
    indices: BTreeSet<Span>,
    index_metadata_places: BTreeMap<Span, LocalPlace>,
    local_places: BTreeMap<Span, LocalPlace>,
    next: usize,
    remainders: BTreeMap<Span, (bool, usize)>,
    anonymous: BTreeMap<(Span, usize), usize>,
    pub closures: BTreeMap<Span, usize>,
    pub environments: BTreeMap<Span, EnvironmentSite>,
    pub capture_fields: BTreeMap<Span, CapturePlace>,
    pub capture_receiver: bool,
    pub capture_writes: bool,
    pub declarations: BTreeMap<usize, Declaration>,
    pub bindings: BTreeMap<Span, usize>,
    pub uses: BTreeMap<Span, usize>,
    pub after: BTreeMap<Span, Live>,
    pub failures: BTreeMap<Span, Live>,
    pub targets: BTreeMap<Span, Span>,
    pub headers: BTreeMap<Span, Live>,
    pub exits: BTreeMap<Span, Live>,
}

pub(super) struct EnvironmentSite {
    pub record: usize,
    pub lexical: Vec<crate::ir::parameters::Argument>,
    pub origin_prefix: usize,
    pub fields: Vec<Span>,
}

#[derive(Clone, Copy)]
pub(super) struct CapturePlace {
    pub field: usize,
    pub mode: ast::CaptureMode,
}

pub(super) struct ClosureSite<'s> {
    pub closure: &'s ast::Closure,
    pub flow: Flow,
    pub sites: Vec<ClosureSite<'s>>,
}

impl Flow {
    #[cfg(test)]
    pub fn resolve(function: &ast::Function) -> Result<Self> {
        Self::with_closures(function).map(|(flow, _)| flow)
    }

    pub fn with_closures(function: &ast::Function) -> Result<(Self, Vec<ClosureSite<'_>>)> {
        Self::resolve_scope(function, &[], &|_| false)
    }

    fn resolve_scope<'s>(
        function: &'s ast::Function,
        captures: &'s [ast::Capture],
        is_outer: &dyn Fn(&str) -> bool,
    ) -> Result<(Self, Vec<ClosureSite<'s>>)> {
        let hidden = usize::from(!captures.is_empty());
        let mut resolver = Resolver {
            is_outer,
            captures: captures
                .iter()
                .rev()
                .enumerate()
                .map(|(field, capture)| {
                    (
                        capture.name.as_str(),
                        CapturePlace {
                            field,
                            mode: capture.mode,
                        },
                    )
                })
                .collect(),
            closures: Vec::new(),
            flow: Self {
                capture_receiver: hidden != 0,
                ..Self::default()
            },
            scopes: vec![BTreeMap::new()],
            loops: Vec::new(),
            next: hidden + function.params.len(),
            pattern_bindings: BTreeMap::new(),
        };
        for (id, parameter) in function.params.iter().enumerate() {
            resolver.scopes[0].insert(parameter.name.clone(), id + hidden);
        }
        resolver.block(&function.body)?;
        resolver.flow.next = resolver.next;
        Ok((resolver.flow, resolver.closures))
    }

    // Remainder arity is known only after nominal field resolution. These
    // anonymous identities have no source uses; their projections are discarded
    // at pattern completion rather than becoming lexical owners.
    pub fn anonymous(&mut self, span: Span, field: usize) -> usize {
        if let Some(&id) = self.anonymous.get(&(span, field)) {
            return id;
        }
        let (mutable, depth) = self.remainders[&span];
        let id = self.next;
        self.next += 1;
        self.anonymous.insert((span, field), id);
        self.declarations.insert(
            id,
            Declaration {
                name: "_".into(),
                mutable,
                depth,
                site: span,
            },
        );
        id
    }

    fn kill_pattern(&self, pattern: &ast::BindingPattern, live: &mut Live) {
        match &pattern.kind {
            ast::BindingPatternKind::Tuple(alternatives)
            | ast::BindingPatternKind::Alternatives(alternatives) => {
                for pattern in alternatives {
                    self.kill_pattern(pattern, live);
                }
            }
            ast::BindingPatternKind::Name { .. }
            | ast::BindingPatternKind::Integer(_)
            | ast::BindingPatternKind::Bool(_) => {
                live.remove(&self.bindings[&pattern.span]);
            }
            ast::BindingPatternKind::Record(record) => self.kill_record_pattern(record, live),
            ast::BindingPatternKind::Constructor { payload, .. } => {
                if let Some(payload) = payload {
                    self.kill_pattern(payload, live);
                }
            }
        }
    }

    fn kill_match_pattern(&self, pattern: &ast::Pattern, live: &mut Live) {
        match &pattern.kind {
            ast::PatternKind::Alternatives(alternatives) => {
                for pattern in alternatives {
                    self.kill_match_pattern(pattern, live);
                }
            }
            ast::PatternKind::Constructor {
                payload: Some(payload),
                ..
            } => self.kill_pattern(payload, live),
            ast::PatternKind::Tuple(items) => {
                for item in items {
                    self.kill_pattern(item, live);
                }
            }
            ast::PatternKind::Record(record) => self.kill_record_pattern(record, live),
            ast::PatternKind::Wildcard | ast::PatternKind::Binding { .. } => {
                live.remove(&self.bindings[&pattern.span]);
            }
            _ => {}
        }
    }

    fn kill_record_pattern(&self, record: &ast::RecordPattern, live: &mut Live) {
        for field in &record.fields {
            if let ast::RecordPatternField::Field { pattern, .. } = field {
                self.kill_pattern(pattern, live);
            }
        }
    }

    pub fn liveness(
        &mut self,
        body: &ast::Block,
        stopped: BTreeSet<Span>,
        indices: BTreeSet<Span>,
        index_metadata_places: BTreeMap<Span, LocalPlace>,
        local_places: BTreeMap<Span, LocalPlace>,
    ) {
        self.indices = indices;
        self.index_metadata_places = index_metadata_places;
        self.local_places = local_places;
        assert!(
            self.after.is_empty(),
            "liveness follows lexical typing once"
        );
        self.stopped = stopped;
        self.block(body, Live::new());
    }

    pub fn local(&self, expression: &ast::Expr) -> Option<usize> {
        match &expression.kind {
            ExprKind::Name(_) => self.uses.get(&expression.span).copied(),
            ExprKind::Field(base, _) | ExprKind::Bracket { base, .. } => self.local(base),
            _ => None,
        }
    }

    fn block(&mut self, block: &ast::Block, mut live: Live) -> Live {
        self.after.insert(block.span, live.clone());
        if let Some(tail) = &block.tail {
            live = self.expression(tail, live);
        }
        for statement in block.statements.iter().rev() {
            // Full-expression cleanup runs after a returning store. Preserve
            // continuation demand before killing newly defined/replaced values
            // for the initializer's earlier evaluation points.
            self.after.insert(statement.span, live.clone());
            live = match &statement.kind {
                StmtKind::Let { value, .. } => {
                    live.remove(&self.bindings[&statement.span]);
                    self.expression(value, live)
                }
                StmtKind::Destructure {
                    pattern,
                    value,
                    otherwise,
                    ..
                } => {
                    self.kill_pattern(pattern, &mut live);
                    if let Some(otherwise) = otherwise {
                        let failure = self.block(otherwise, Live::new());
                        self.failures.insert(statement.span, failure.clone());
                        live.union(&failure);
                    }
                    self.expression(value, live)
                }
                StmtKind::Assign {
                    operator: Some(_),
                    target,
                    value,
                } => {
                    let before_rhs = self.expression(value, live);
                    self.expression(target, before_rhs)
                }
                StmtKind::Assign {
                    operator: None,
                    target,
                    value,
                } => {
                    // Only exact owned local/static fields replace a known
                    // subtree. An Element path can name coexistent members.
                    if let Some(place) = self.local_places.get(&target.span)
                        && place
                            .fields
                            .iter()
                            .all(|part| matches!(part, Component::Field(_)))
                    {
                        live.kill(place.local, &place.fields);
                    } else if let Some(id) = self.local(target) {
                        live.remove(&id);
                    }
                    // The address is evaluated after the prepared RHS. Its
                    // descriptor demand is therefore live across the RHS; the
                    // RHS may re-add a whole local killed at the store point.
                    let live = self.place_address(target, live);
                    self.expression(value, live)
                }
                StmtKind::Return(value) => self.expression(value, Live::new()),
                StmtKind::Expr(value) => self.expression(value, live),
                StmtKind::Break { value, .. } => {
                    let exit = self.exits[&self.targets[&statement.span]].clone();
                    self.after.insert(statement.span, exit.clone());
                    match value {
                        Some(value) => self.expression(value, exit),
                        None => exit,
                    }
                }
                StmtKind::Continue { .. } => {
                    let header = self.headers[&self.targets[&statement.span]].clone();
                    self.after.insert(statement.span, header.clone());
                    header
                }
                StmtKind::While {
                    condition, body, ..
                } => self.loop_live(statement.span, Some(condition), body, live),
            };
        }
        live
    }

    fn loop_live(
        &mut self,
        target: Span,
        condition: Option<&ast::Expr>,
        body: &ast::Block,
        exit: Live,
    ) -> Live {
        self.after.insert(target, exit.clone());
        self.exits.insert(target, exit.clone());
        let mut header = Live::new();
        loop {
            // Keep every enclosing header/exit available while traversing inner
            // loops: a labeled jump can bypass any number of their backedges.
            self.headers.insert(target, header.clone());
            let mut next = self.block(body, header.clone());
            if let Some(condition) = condition {
                next.union(&exit); // condition-false edge
                next = self.expression(condition, next);
            }
            if next == header {
                return header;
            }
            header = next;
        }
    }

    // Computing a direct owned address does not inspect its old contents.
    // Indexes still run once and demand current metadata after their effects;
    // through-reference addresses instead evaluate the real descriptor value.
    fn place_address(&mut self, expression: &ast::Expr, live: Live) -> Live {
        self.after.insert(expression.span, live.clone());
        self.address(expression, live)
    }

    fn address(&mut self, expression: &ast::Expr, mut live: Live) -> Live {
        match &expression.kind {
            ExprKind::Name(_) => live,
            ExprKind::Pipe { input, stage, .. } => {
                live = self.place_address(stage, live);
                self.expression(input, live)
            }
            ExprKind::Field(base, _) if self.local_places.contains_key(&expression.span) => {
                self.place_address(base, live)
            }
            ExprKind::Bracket { base, arguments } if self.indices.contains(&expression.span) => {
                let metadata = self.index_metadata_places.get(&expression.span);
                if let Some(place) = metadata {
                    live.demand_at(place.local, &place.fields, expression.span);
                }
                let current_slot = metadata.is_some();
                for arg in arguments.terms.iter().rev() {
                    if let ast::BracketArg::Term(term) = arg {
                        live = self.expression(term, live);
                    }
                }
                if current_slot {
                    // Fat dereference retains descriptor STORAGE as its recipe,
                    // unlike a thin pointer captured before index evaluation.
                    let base = match &base.kind {
                        ExprKind::Deref(inner) => inner,
                        _ => base,
                    };
                    self.place_address(base, live)
                } else {
                    self.expression(base, live)
                }
            }
            _ => self.expression(expression, live),
        }
    }

    fn expression(&mut self, expression: &ast::Expr, mut live: Live) -> Live {
        // No continuation demand crosses a statically nonreturning operand.
        // Jumps restore their own target's demand below; prepared operands
        // are retained separately by the access walk.
        if self.stopped.contains(&expression.span) {
            live.clear();
        }
        self.after.insert(expression.span, live.clone());
        match &expression.kind {
            ExprKind::Name(_) => {
                if let Some(id) = self.local(expression) {
                    live.demand_at(id, &[], expression.span);
                }
                live
            }
            ExprKind::Borrow { place: inner, .. }
            | ExprKind::Deref(inner)
            | ExprKind::Move(inner)
            | ExprKind::Unary(_, inner)
            | ExprKind::Try(inner) => self.expression(inner, live),
            ExprKind::Field(inner, _) => {
                if let Some(place) = self.local_places.get(&expression.span) {
                    live.demand_at(place.local, &place.fields, expression.span);
                    self.address(expression, live)
                } else {
                    self.expression(inner, live)
                }
            }
            ExprKind::Bracket { base, .. } => {
                if self.indices.contains(&expression.span) {
                    if let Some(place) = self.local_places.get(&expression.span) {
                        live.demand_at(place.local, &place.fields, expression.span);
                    }
                    self.address(expression, live)
                } else {
                    self.expression(base, live)
                }
            }
            ExprKind::TypeForm(_) => live,
            ExprKind::Closure(closure) => {
                for capture in closure.captures.iter().rev() {
                    live = self.expression(&capture.initializer, live);
                }
                live
            }
            ExprKind::Binary(_, left, right) => {
                let before_right = self.expression(right, live.clone());
                // Short-circuiting also has an edge that skips the right side.
                if matches!(
                    expression.kind,
                    ExprKind::Binary(ast::Binary::And | ast::Binary::Or, _, _)
                ) {
                    live.union(&before_right);
                } else {
                    live = before_right;
                }
                self.expression(left, live)
            }
            ExprKind::Pipe { input, stage, .. } => {
                let before_stage = self.expression(stage, live);
                self.expression(input, before_stage)
            }
            ExprKind::Call { callee, args, .. } => {
                for argument in args.iter().rev() {
                    live = self.expression(argument, live);
                }
                self.expression(callee, live)
            }
            ExprKind::RepeatArray { value, .. } => self.expression(value, live),
            ExprKind::Tuple(items) | ExprKind::Array(items) => {
                for item in items.iter().rev() {
                    live = self.expression(item, live);
                }
                live
            }
            ExprKind::Record { fields, .. } => {
                for (_, value) in fields.iter().rev() {
                    live = self.expression(value, live);
                }
                live
            }
            ExprKind::If {
                condition,
                then_block,
                else_block,
            } => {
                let mut continuation = self.block(then_block, live.clone());
                continuation.union(&match else_block {
                    Some(body) => self.block(body, live),
                    None => live,
                });
                self.expression(condition, continuation)
            }
            ExprKind::Match { value, arms, .. } => {
                let mut continuation = Live::new();
                for arm in arms.iter().rev() {
                    let mut before = self.block(&arm.body, live.clone());
                    self.after.insert(arm.pattern.span, before.clone());
                    if let Some(guard) = &arm.guard {
                        before.union(&continuation);
                        // An overlapping alternative can evaluate this guard
                        // again. Retain its own outer uses on the retry edge.
                        let again = self.expression(guard, before.clone());
                        before.union(&again);
                        before = self.expression(guard, before);
                    }
                    self.kill_match_pattern(&arm.pattern, &mut before);
                    continuation.union(&before);
                }
                self.expression(value, continuation)
            }
            ExprKind::Loop { body, .. } => self.loop_live(expression.span, None, body, live),
            ExprKind::For(body) | ExprKind::Block(body) => self.block(body, live),
            ExprKind::Number(_)
            | ExprKind::Bool(_)
            | ExprKind::Bytes(_)
            | ExprKind::Text(_)
            | ExprKind::Unit
            | ExprKind::ContextualCase(_) => live,
        }
    }
}

struct Resolver<'s, 'scope> {
    flow: Flow,
    is_outer: &'scope dyn Fn(&str) -> bool,
    captures: BTreeMap<&'s str, CapturePlace>,
    closures: Vec<ClosureSite<'s>>,
    scopes: Vec<BTreeMap<String, usize>>,
    loops: Vec<(Span, Option<String>, Option<ast::LoopStatement>)>,
    next: usize,
    pattern_bindings: BTreeMap<String, usize>,
}

impl<'s> Resolver<'s, '_> {
    fn bind(&mut self, name: &str, mutable: bool, span: Span) {
        let id = self.next;
        self.next += 1;
        self.flow.bindings.insert(span, id);
        self.flow.declarations.insert(
            id,
            Declaration {
                name: name.into(),
                mutable,
                depth: self.scopes.len() - 1,
                site: span,
            },
        );
        if name != "_" {
            self.scopes
                .last_mut()
                .expect("lexical scope")
                .insert(name.into(), id);
        }
    }

    fn same_names(
        expected: &mut Option<BTreeSet<String>>,
        names: &BTreeSet<String>,
        span: Span,
    ) -> Result<()> {
        if expected.as_ref().is_some_and(|expected| expected != names) {
            return Err(Diagnostic::new(
                span,
                "N001",
                "alternative patterns must bind the same names",
            ));
        }
        *expected = Some(names.clone());
        Ok(())
    }

    fn bind_pattern(
        &mut self,
        name: &str,
        mutable: bool,
        span: Span,
        names: &mut BTreeSet<String>,
    ) -> Result<()> {
        if name != "_" && !names.insert(name.into()) {
            return Err(Diagnostic::new(
                span,
                "N001",
                "duplicate binding in one pattern",
            ));
        }
        if let Some(&local) = self.pattern_bindings.get(name) {
            if self.flow.declarations[&local].mutable != mutable {
                return Err(Diagnostic::new(
                    span,
                    "T001",
                    "alternative patterns must use the same binding permissions",
                ));
            }
            self.flow.bindings.insert(span, local);
        } else {
            self.bind(name, mutable, span);
            if name != "_" {
                self.pattern_bindings
                    .insert(name.into(), self.flow.bindings[&span]);
            }
        }
        Ok(())
    }

    fn match_pattern(
        &mut self,
        pattern: &'s ast::Pattern,
        names: &mut BTreeSet<String>,
    ) -> Result<()> {
        match &pattern.kind {
            ast::PatternKind::Alternatives(alternatives) => {
                let before = names.clone();
                let mut expected = None;
                for pattern in alternatives {
                    names.clone_from(&before);
                    self.match_pattern(pattern, names)?;
                    Self::same_names(&mut expected, names, pattern.span)?;
                }
            }
            ast::PatternKind::Constructor { path, payload } => {
                if let ast::ConstructorPath::Qualified(path) = path {
                    self.expression(path)?;
                }
                if let Some(payload) = payload {
                    self.pattern(payload, false, names)?;
                }
            }
            ast::PatternKind::Tuple(items) => {
                for item in items {
                    self.pattern(item, false, names)?;
                }
            }
            ast::PatternKind::Record(record) => self.record_pattern(record, false, names)?,
            ast::PatternKind::Wildcard => self.bind("_", false, pattern.span),
            ast::PatternKind::Binding { name, mutable } => {
                self.bind_pattern(name, *mutable, pattern.span, names)?;
            }
            _ => {}
        }
        Ok(())
    }

    fn pattern(
        &mut self,
        pattern: &'s ast::BindingPattern,
        mutable: bool,
        names: &mut BTreeSet<String>,
    ) -> Result<()> {
        match &pattern.kind {
            ast::BindingPatternKind::Alternatives(alternatives) => {
                let before = names.clone();
                let mut expected = None;
                for pattern in alternatives {
                    names.clone_from(&before);
                    self.pattern(pattern, mutable, names)?;
                    Self::same_names(&mut expected, names, pattern.span)?;
                }
            }
            ast::BindingPatternKind::Tuple(items) => {
                for item in items {
                    self.pattern(item, mutable, names)?;
                }
            }
            ast::BindingPatternKind::Integer(_) | ast::BindingPatternKind::Bool(_) => {
                self.bind("_", false, pattern.span)
            }
            ast::BindingPatternKind::Name {
                name,
                mutable: leaf_mutable,
            } => self.bind_pattern(name, mutable || *leaf_mutable, pattern.span, names)?,
            ast::BindingPatternKind::Record(record) => {
                self.record_pattern(record, mutable, names)?
            }
            ast::BindingPatternKind::Constructor { path, payload } => {
                if let ast::ConstructorPath::Qualified(path) = path {
                    self.expression(path)?;
                }
                if let Some(payload) = payload {
                    self.pattern(payload, mutable, names)?;
                }
            }
        }
        Ok(())
    }

    fn record_pattern(
        &mut self,
        record: &'s ast::RecordPattern,
        mutable: bool,
        names: &mut BTreeSet<String>,
    ) -> Result<()> {
        self.expression(&record.path)?;
        for field in &record.fields {
            match field {
                ast::RecordPatternField::Field { pattern, .. } => {
                    self.pattern(pattern, mutable, names)?
                }
                ast::RecordPatternField::Remainder(span) => {
                    self.flow
                        .remainders
                        .insert(*span, (mutable, self.scopes.len() - 1));
                }
            }
        }
        Ok(())
    }

    fn block(&mut self, block: &'s ast::Block) -> Result<()> {
        self.scopes.push(BTreeMap::new());
        for statement in &block.statements {
            match &statement.kind {
                StmtKind::Let {
                    name,
                    mutable,
                    value,
                    ..
                } => {
                    self.expression(value)?;
                    self.bind(name, *mutable, statement.span);
                }
                StmtKind::Destructure {
                    pattern,
                    mutable,
                    value,
                    otherwise,
                    ..
                } => {
                    self.expression(value)?;
                    if let Some(otherwise) = otherwise {
                        self.block(otherwise)?;
                    }
                    self.pattern_bindings.clear();
                    self.pattern(pattern, *mutable, &mut BTreeSet::new())?;
                    self.pattern_bindings.clear();
                }
                StmtKind::Assign {
                    operator,
                    target,
                    value,
                } => {
                    if operator.is_some() {
                        self.expression(target)?;
                        self.expression(value)?;
                    } else {
                        self.expression(value)?;
                        self.expression(target)?;
                    }
                    self.capture_write(target);
                }
                StmtKind::Return(value) | StmtKind::Expr(value) => self.expression(value)?,
                StmtKind::Break { label, value } => {
                    self.jump(statement.span, label.as_ref(), value.is_some())?;
                    if let Some(value) = value {
                        self.expression(value)?;
                    }
                }
                StmtKind::Continue { label } => self.jump(statement.span, label.as_ref(), false)?,
                StmtKind::While {
                    label,
                    condition,
                    body,
                } => {
                    self.loops.push((
                        statement.span,
                        label.as_ref().map(|label| label.name.clone()),
                        Some(ast::LoopStatement::While),
                    ));
                    self.expression(condition)?;
                    self.block(body)?;
                    self.loops.pop();
                }
            }
        }
        if let Some(tail) = &block.tail {
            self.expression(tail)?;
        }
        self.scopes.pop();
        Ok(())
    }

    fn jump(
        &mut self,
        span: Span,
        label: Option<&ast::OriginExpr>,
        carries_value: bool,
    ) -> Result<()> {
        if self.loops.is_empty() {
            return Err(Diagnostic::new(
                span,
                "T005",
                "jump needs an enclosing loop",
            ));
        }
        let target = self.loops.iter().rev().find(|(_, name, _)| {
            label.is_none_or(|label| name.as_deref() == Some(label.name.as_str()))
        });
        let Some((target, _, statement)) = target else {
            return Err(Diagnostic::new(
                label
                    .expect("unlabeled jump selects the enclosing loop")
                    .span,
                "N002",
                "unknown loop label",
            ));
        };
        if carries_value && let Some(statement) = statement {
            let kind = match statement {
                ast::LoopStatement::While => "while",
                ast::LoopStatement::For => "for",
            };
            return Err(Diagnostic::new(
                span,
                "T001",
                format!("break in a {kind} cannot carry a value"),
            ));
        }
        self.flow.targets.insert(span, *target);
        Ok(())
    }

    fn use_root(&mut self, span: Span, name: &str) -> Result<()> {
        if let Some(id) = self.scopes.iter().rev().find_map(|scope| scope.get(name)) {
            self.flow.uses.insert(span, *id);
        } else if let Some(&field) = self.captures.get(name) {
            self.flow.uses.insert(span, 0);
            self.flow.capture_fields.insert(span, field);
        } else if (self.is_outer)(name) {
            return Err(Diagnostic::new(
                span,
                "T001",
                if self.captures.is_empty() {
                    format!("fn[] cannot capture outer local {name}")
                } else {
                    format!("capture list does not include outer local {name}")
                },
            ));
        }
        Ok(())
    }

    fn type_form(&mut self, ty: &ast::TypeExpr) -> Result<()> {
        match &ty.kind {
            ast::TypeExprKind::Tuple(items) => {
                for item in items {
                    self.type_form(item)?;
                }
            }
            ast::TypeExprKind::Named { path, args } => {
                self.use_root(ty.span, &path[0])?;
                for arg in args.iter().flatten() {
                    if let ast::TypeArg::Type(ty) = arg {
                        self.type_form(ty)?;
                    }
                }
            }
            ast::TypeExprKind::Reference { referent, .. } => self.type_form(referent)?,
            ast::TypeExprKind::Projection {
                subject, contract, ..
            } => {
                self.type_form(subject)?;
                self.type_form(contract)?;
            }
            ast::TypeExprKind::FunctionPointer {
                invocation,
                params,
                result,
            } => {
                for bound in invocation.iter().flat_map(|domain| &domain.bounds) {
                    for arg in [&bound.subject, &bound.requirement] {
                        if let ast::TypeArg::Type(ty) = arg {
                            self.type_form(ty)?;
                        }
                    }
                }
                for ty in params {
                    self.type_form(ty)?;
                }
                self.type_form(result)?;
            }
        }
        Ok(())
    }

    fn capture_write(&mut self, target: &ast::Expr) {
        // Writable captures currently expose scalar places. A direct
        // assignment or explicit exclusive borrow is the only way to
        // write through one (there is no mutable scalar method).
        self.flow.capture_writes |= self
            .flow
            .capture_fields
            .get(&target.span)
            .is_some_and(|capture| capture.mode.writable());
    }

    fn expression(&mut self, expression: &'s ast::Expr) -> Result<()> {
        match &expression.kind {
            ExprKind::Name(name) => self.use_root(expression.span, name)?,
            ExprKind::Closure(closure) => {
                // Every initializer resolves in the caller, not in a scope
                // extended by the earlier captures.
                let mut names = BTreeSet::new();
                for capture in &closure.captures {
                    if capture.name == "_" || !names.insert(capture.name.as_str()) {
                        return Err(Diagnostic::new(
                            capture.name_span,
                            "N001",
                            "duplicate or anonymous capture binding",
                        ));
                    }
                    self.expression(&capture.initializer)?;
                }
                // The child has fresh bindings and loop targets. Detect outer
                // roots without snapshotting every binding at each literal.
                let is_outer = |name: &str| {
                    self.scopes
                        .iter()
                        .rev()
                        .any(|scope| scope.contains_key(name))
                        || self.captures.contains_key(name)
                        || (self.is_outer)(name)
                };
                let (flow, sites) =
                    Flow::resolve_scope(&closure.function, &closure.captures, &is_outer)?;
                self.closures.push(ClosureSite {
                    closure,
                    flow,
                    sites,
                });
            }
            ExprKind::Borrow { exclusive, place } => {
                self.expression(place)?;
                if *exclusive {
                    self.capture_write(place);
                }
            }
            ExprKind::Deref(inner)
            | ExprKind::Move(inner)
            | ExprKind::Unary(_, inner)
            | ExprKind::Field(inner, _)
            | ExprKind::Try(inner) => self.expression(inner)?,
            ExprKind::Bracket { base, arguments } => {
                self.expression(base)?;
                for arg in &arguments.terms {
                    if let ast::BracketArg::Term(term) = arg {
                        self.expression(term)?;
                    }
                }
            }
            ExprKind::TypeForm(ty) => self.type_form(ty)?,
            ExprKind::Binary(_, left, right) => {
                self.expression(left)?;
                self.expression(right)?;
            }
            ExprKind::Pipe { input, stage, .. } => {
                self.expression(input)?;
                self.expression(stage)?;
            }
            ExprKind::Call { callee, args, .. } => {
                self.expression(callee)?;
                for argument in args {
                    self.expression(argument)?;
                }
            }
            ExprKind::RepeatArray { value, .. } => self.expression(value)?,
            ExprKind::Tuple(items) | ExprKind::Array(items) => {
                for item in items {
                    self.expression(item)?;
                }
            }
            ExprKind::Record { path, fields } => {
                self.expression(path)?;
                for (_, value) in fields {
                    self.expression(value)?;
                }
            }
            ExprKind::If {
                condition,
                then_block,
                else_block,
            } => {
                self.expression(condition)?;
                self.block(then_block)?;
                if let Some(body) = else_block {
                    self.block(body)?;
                }
            }
            ExprKind::Match { value, arms, .. } => {
                self.expression(value)?;
                for arm in arms {
                    self.scopes.push(BTreeMap::new());
                    self.pattern_bindings.clear();
                    self.match_pattern(&arm.pattern, &mut BTreeSet::new())?;
                    self.pattern_bindings.clear();
                    if let Some(guard) = &arm.guard {
                        self.expression(guard)?;
                    }
                    self.block(&arm.body)?;
                    self.scopes.pop();
                }
            }
            ExprKind::Loop {
                label,
                body,
                statement,
            } => {
                self.loops.push((
                    expression.span,
                    label.as_ref().map(|label| label.name.clone()),
                    *statement,
                ));
                self.block(body)?;
                self.loops.pop();
            }
            ExprKind::For(body) | ExprKind::Block(body) => self.block(body)?,
            ExprKind::Number(_)
            | ExprKind::Bool(_)
            | ExprKind::Bytes(_)
            | ExprKind::Text(_)
            | ExprKind::Unit
            | ExprKind::ContextualCase(_) => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn function(text: &str) -> ast::Function {
        let module = crate::parser::parse(text, 7).unwrap();
        let ast::Decl::Function(function) = module.declarations.into_iter().next().unwrap() else {
            panic!("expected function");
        };
        function
    }

    fn resolve(function: &ast::Function) -> Result<Flow> {
        let mut flow = Flow::resolve(function)?;
        flow.liveness(
            &function.body,
            BTreeSet::new(),
            BTreeSet::new(),
            BTreeMap::new(),
            BTreeMap::new(),
        );
        for live in flow
            .after
            .values_mut()
            .chain(flow.headers.values_mut())
            .chain(flow.exits.values_mut())
        {
            live.erase_witnesses();
        }
        Ok(flow)
    }

    fn span(text: &str, fragment: &str) -> Span {
        let start = text.find(fragment).unwrap();
        Span {
            source: 7,
            start,
            end: start + fragment.len(),
        }
    }

    fn target(flow: &Flow, text: &str, jump: &str, prefix: &str) -> Span {
        let resolved = flow.targets[&span(text, jump)];
        assert_eq!(resolved.start, text.find(prefix).unwrap(), "{jump}");
        assert_eq!(resolved.source, 7);
        assert!(text[resolved.start..resolved.end].ends_with('}'));
        resolved
    }

    #[test]
    fn resolves_nearest_targets_and_shadowed_labels_in_a_distinct_namespace() {
        let text = "fn f[origin outer](outer:i64)->void{'outer: loop {while true {break; continue 'outer}; 'outer: loop {break 'outer outer; continue}; break 'outer}}";
        let function = function(text);
        let flow = resolve(&function).unwrap();
        let outer = target(&flow, text, "continue 'outer", "'outer: loop {while");
        let inner = target(&flow, text, "break 'outer outer", "'outer: loop {break");
        target(&flow, text, "break", "while true");
        assert_ne!(outer, inner);
        let last_jump = function.body.tail.as_ref().unwrap();
        let ExprKind::Loop { body, .. } = &last_jump.kind else {
            panic!()
        };
        let StmtKind::Expr(inner_loop) = &body.statements[1].kind else {
            panic!()
        };
        let ExprKind::Loop {
            body: inner_body, ..
        } = &inner_loop.kind
        else {
            panic!()
        };
        assert_eq!(flow.targets[&inner_body.statements[1].span], inner);
        let last = body.statements.last().unwrap();
        assert_eq!(flow.targets[&last.span], outer);
        let payload = span(text, "outer; continue");
        assert_eq!(
            flow.uses[&Span {
                end: payload.start + "outer".len(),
                ..payload
            }],
            0
        );
    }

    #[test]
    fn assignment_liveness_and_bindings_follow_rhs_then_late_target() {
        let syntax = function("fn f(p:mut[static] i64,value:i64)->void{deref p=value}");
        let flow = resolve(&syntax).unwrap();
        let StmtKind::Assign {
            operator: None,
            target,
            value,
        } = &syntax.body.statements[0].kind
        else {
            panic!("assignment");
        };
        assert_eq!(flow.after[&value.span], Live::from([0]));
        assert!(flow.after[&target.span].is_empty());

        let syntax =
            function("fn f(slot:mut i64,value:i64)->void{deref slot=value; use(deref slot)}");
        let flow = resolve(&syntax).unwrap();
        let StmtKind::Assign {
            operator: None,
            target,
            value,
        } = &syntax.body.statements[0].kind
        else {
            panic!("assignment");
        };
        assert_eq!(flow.after[&target.span], Live::from([0]));
        assert_eq!(flow.after[&value.span], Live::from([0]));

        let syntax = function("fn f(var slot:i64,value:i64)->void{slot=value; use(slot)}");
        let flow = resolve(&syntax).unwrap();
        let StmtKind::Assign {
            operator: None,
            target,
            value,
        } = &syntax.body.statements[0].kind
        else {
            panic!("assignment");
        };
        assert!(flow.after[&target.span].is_empty());
        assert!(flow.after[&value.span].is_empty());

        let syntax = function("fn f()->void{deref {let lhs=pointer();lhs}={let rhs=1;rhs}}");
        let flow = resolve(&syntax).unwrap();
        let StmtKind::Assign {
            operator: None,
            target,
            value,
        } = &syntax.body.statements[0].kind
        else {
            panic!("assignment");
        };
        let ExprKind::Deref(target) = &target.kind else {
            panic!("dereference")
        };
        let ExprKind::Block(target) = &target.kind else {
            panic!("target block")
        };
        let ExprKind::Block(value) = &value.kind else {
            panic!("RHS block")
        };
        assert_eq!(flow.bindings[&value.statements[0].span], 0);
        assert_eq!(flow.bindings[&target.statements[0].span], 1);
    }

    #[test]
    fn while_target_is_in_scope_during_condition_evaluation() {
        let text = "fn f()->void{'test: while {continue 'test; false} {break 'test}}";
        let flow = resolve(&function(text)).unwrap();
        let header = target(&flow, text, "continue 'test", "'test: while");
        assert_eq!(target(&flow, text, "break 'test", "'test: while"), header);
        assert!(flow.headers[&header].is_empty());
    }

    #[test]
    fn jump_errors_include_unreachable_source_and_do_not_cross_functions() {
        for (text, code, message, fragment) in [
            (
                "fn f()->void{break}",
                "T005",
                "jump needs an enclosing loop",
                "break",
            ),
            (
                "fn f()->void{continue 'missing}",
                "T005",
                "jump needs an enclosing loop",
                "continue 'missing",
            ),
            (
                "fn f()->void{loop {break 'missing}}",
                "N002",
                "unknown loop label",
                "'missing",
            ),
            (
                "fn f()->void{loop {return; continue 'missing}}",
                "N002",
                "unknown loop label",
                "'missing",
            ),
            (
                "fn f()->void{'x: loop {break}; break 'x}",
                "T005",
                "jump needs an enclosing loop",
                "break 'x",
            ),
        ] {
            let error = resolve(&function(text)).err().unwrap();
            assert_eq!(error.code, code, "{text}");
            assert_eq!(error.message, message, "{text}");
            assert_eq!(error.span, span(text, fragment), "{text}");
        }
        let module = crate::parser::parse(
            "fn a()->void{'x: loop {break}}\nfn b()->void{loop {continue 'x}}",
            7,
        )
        .unwrap();
        let ast::Decl::Function(first) = &module.declarations[0] else {
            panic!()
        };
        let ast::Decl::Function(second) = &module.declarations[1] else {
            panic!()
        };
        assert!(resolve(first).is_ok());
        assert_eq!(resolve(second).err().unwrap().code, "N002");
    }

    #[test]
    fn break_payload_uses_target_exit_not_the_unreachable_suffix() {
        let text = "fn f(payload:i64, exit:i64, dead:i64)->void{let result=loop {break payload; use(dead)}; use(exit)}";
        let flow = resolve(&function(text)).unwrap();
        let target = target(&flow, text, "break payload", "loop {");
        assert_eq!(flow.exits[&target], Live::from([1]));
        assert_eq!(flow.after[&target], Live::from([1]));
        assert_eq!(flow.headers[&target], Live::from([0, 1]));
        assert_eq!(flow.after[&span(text, "break payload")], Live::from([1]));
        let payload = span(text, "payload; use");
        assert_eq!(
            flow.after[&Span {
                end: payload.start + "payload".len(),
                ..payload
            }],
            Live::from([1])
        );
    }

    #[test]
    fn structural_backedges_do_not_import_unreachable_breaks_or_predict_constants() {
        for (body, expected) in [
            ("continue", Live::new()),
            ("continue; break exit", Live::new()),
            ("return; break exit", Live::new()),
            ("if false {break exit}", Live::from([0])),
        ] {
            let text = format!("fn f(exit:i64)->void{{loop {{{body}}}; use(exit)}}");
            let flow = resolve(&function(&text)).unwrap();
            let target = span(&text, &format!("loop {{{body}}}"));
            assert_eq!(flow.headers[&target], expected, "{body}");
            assert_eq!(flow.after[&target], Live::from([0]), "{body}");
        }
    }

    #[test]
    fn nested_outer_jumps_use_enclosing_fixed_points_and_preserve_binding_ids() {
        let text = "fn f(seed:i64, exit:i64)->void{var x=seed; 'outer: while ready(x) {let Pair{left:borrowed,right:_}=make(x); loop {if choose {continue 'outer} else {use(borrowed); break 'outer}; use(exit)}}; use(exit)}";
        let flow = resolve(&function(text)).unwrap();
        let outer = target(&flow, text, "continue 'outer", "'outer: while");
        let inner = span(
            text,
            "loop {if choose {continue 'outer} else {use(borrowed); break 'outer}; use(exit)}",
        );
        assert_eq!(flow.bindings[&span(text, "var x=seed")], 2);
        let borrowed = span(text, "borrowed,right");
        assert_eq!(
            flow.bindings[&Span {
                end: borrowed.start + "borrowed".len(),
                ..borrowed
            }],
            3
        );
        let ignored = span(text, "_}=make");
        assert_eq!(
            flow.bindings[&Span {
                end: ignored.start + 1,
                ..ignored
            }],
            4
        );
        assert_eq!(flow.exits[&outer], Live::from([1]));
        assert_eq!(flow.after[&outer], Live::from([1]));
        assert_eq!(flow.headers[&outer], Live::from([1, 2]));
        assert_eq!(
            flow.after[&span(text, "continue 'outer")],
            flow.headers[&outer]
        );
        assert_eq!(flow.headers[&inner], Live::from([1, 2, 3]));
        assert_eq!(target(&flow, text, "break 'outer", "'outer: while"), outer);
        let payload = span(text, "borrowed); break");
        assert_eq!(
            flow.after[&Span {
                end: payload.start + "borrowed".len(),
                ..payload
            }],
            Live::from([1])
        );
    }
}
