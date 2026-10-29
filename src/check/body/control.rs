//! Lexically targeted exits and full-state loop fixed points.
use super::{FunctionChecker, memory::Snapshot};
use crate::ast;
use crate::ir::{self, Expr, ExprKind, Place, PlaceRoot, Ty, borrowing::Borrowing};
use crate::source::{Diagnostic, Result, Span};

#[derive(Clone)]
pub(super) struct Target {
    id: Span,
    while_loop: bool,
    pub(super) hypothetical: bool,
    entry: Snapshot,
    depth: usize,
    arguments: usize,
    values: usize,
    expected: Option<Ty>,
    required: bool,
    ty: Option<Ty>,
    breaks: Vec<Exit>,
    continues: Vec<Snapshot>,
}

#[derive(Clone)]
struct Exit {
    memory: Snapshot,
    borrowing: Borrowing,
}

struct CheckedLoop {
    condition: Option<Expr>,
    body: ir::Block,
    ty: Ty,
    borrowing: Borrowing,
}

impl FunctionChecker<'_> {
    pub(super) fn check_bool_region(
        &mut self,
        syntax: &ast::Expr,
        boundary: &'static str,
    ) -> Result<Expr> {
        self.cleanup_regions.push();
        let value = self.expr(syntax, Some(&Ty::Bool))?;
        // Acquire the bits while their source storage is still alive. Cleanup
        // may mutate that storage, but cannot change the selected control edge.
        let value = self.own(value)?;
        let continuing = self.program.inhabited(&value.ty);
        self.end_cleanup_region(syntax.span, continuing)
            .map_err(|mut error| {
                if error.code == "B002" {
                    error.message =
                        "implicit Drop of a Bool-expression temporary conflicts with a live loan"
                            .into();
                }
                error.related(syntax.span, boundary)
            })?;
        Ok(value)
    }

    pub(super) fn check_while(
        &mut self,
        id: Span,
        condition: &ast::Expr,
        body: &ast::Block,
    ) -> Result<ir::Stmt> {
        let checked = self.solve_loop(id, Some(condition), body, Some(&Ty::Unit), true)?;
        Ok(ir::Stmt::While {
            target: id,
            condition: checked.condition.expect("while condition"),
            body: checked.body,
            continuing: checked.ty != Ty::Never,
        })
    }

    pub(super) fn check_unconditional_loop(
        &mut self,
        id: Span,
        body: &ast::Block,
        expected: Option<&Ty>,
        required: bool,
    ) -> Result<Expr> {
        let checked = self.solve_loop(id, None, body, expected, required)?;
        let mut value = self.expression(checked.ty, ExprKind::Loop { body: checked.body }, id);
        value.borrowing = checked.borrowing;
        Ok(value)
    }

    pub(super) fn check_break(
        &mut self,
        span: Span,
        syntax: Option<&ast::Expr>,
    ) -> Result<ir::Stmt> {
        let id = self.flow.targets[&span];
        let index = self
            .controls
            .iter()
            .position(|target| target.id == id)
            .expect("resolved loop target");
        if self.controls[index].while_loop && syntax.is_some() {
            return Err(Diagnostic::new(
                span,
                "T001",
                "break in a while cannot carry a value",
            ));
        }
        let expected = self.controls[index]
            .ty
            .clone()
            .or_else(|| self.controls[index].expected.clone());
        let hypothetical = self.controls[index].hypothetical;
        let required =
            !hypothetical && (self.controls[index].ty.is_some() || self.controls[index].required);
        let mut value = match syntax {
            Some(syntax) => self.expr_context(syntax, expected.as_ref(), true, required)?,
            None => self.expression(Ty::Unit, ExprKind::Unit, span),
        };
        if !self.program.inhabited(&value.ty) {
            return Ok(ir::Stmt::Expr(value));
        }
        if !hypothetical {
            if self.controls[index].ty.is_none() {
                let ty = if value.ty.borrow().is_some() && expected.is_none() {
                    self.typing.ty(id).clone()
                } else {
                    value.ty.clone()
                };
                self.controls[index].ty = Some(ty);
            }
            let ty = self.controls[index]
                .ty
                .clone()
                .expect("continuing break type");
            value = self.coerce(value, &ty)?;
        }
        value = self.own(value)?;
        // Like native lowering, prepare the result outside the crossed regions
        // before taking the exit snapshot. Continue leaves it uninitialized.
        self.transfer_temporary(
            &value,
            id,
            self.controls[index].entry.cleanup_regions.len() - 1,
            self.controls[index].depth,
        );
        let live = self.flow.exits[&id].clone();
        let exit = self.jump_memory(index, &live, Some(&value.borrowing), span)?;
        value.borrowing = exit.borrowing.clone();
        if !hypothetical {
            self.controls[index].breaks.push(exit);
        }
        Ok(ir::Stmt::Break {
            target: id,
            value: syntax.map(|_| value),
        })
    }

    pub(super) fn check_continue(&mut self, span: Span) -> Result<ir::Stmt> {
        let id = self.flow.targets[&span];
        let index = self
            .controls
            .iter()
            .position(|target| target.id == id)
            .expect("resolved loop target");
        let live = self.flow.headers[&id].clone();
        let memory = self.jump_memory(index, &live, None, span)?.memory;
        if !self.controls[index].hypothetical {
            self.controls[index].continues.push(memory);
        }
        Ok(ir::Stmt::Continue { target: id })
    }

    fn jump_memory(
        &mut self,
        index: usize,
        live: &std::collections::BTreeSet<usize>,
        value: Option<&Borrowing>,
        span: Span,
    ) -> Result<Exit> {
        let target = &self.controls[index];
        let escapes = |place: &ir::Place| match &place.root {
            PlaceRoot::Local(id) => !target.entry.locals.contains_key(id),
            PlaceRoot::Temporary(owner) => !target.entry.temporaries.contains_key(owner),
            PlaceRoot::Member(scope) => !target
                .entry
                .members
                .iter()
                .any(|member| member.scope == **scope),
            PlaceRoot::Incoming(_) | PlaceRoot::Through { .. } => false,
        };
        let retained = value
            .into_iter()
            .chain(
                live.iter()
                    .filter_map(|id| {
                        self.states
                            .get(id)
                            .filter(|state| state.may_own(*id, &self.capabilities))
                    })
                    .map(|state| &state.borrowing),
            )
            .chain(self.incoming_contents.values())
            .chain(
                self.temporary_contents
                    .iter()
                    .filter(|(owner, _)| target.entry.temporaries.contains_key(owner))
                    .map(|(_, contents)| &contents.borrowing),
            );
        for borrowing in retained {
            if self
                .retained_places(borrowing.positions().cloned())
                .iter()
                .any(&escapes)
            {
                return Err(Diagnostic::new(
                    span,
                    "B003",
                    "live borrow would outlive its owner at loop exit",
                ));
            }
        }
        // Only preparations made outside this target survive its jump. A jump
        // abandons crossed calls, but an inner operand-loop retains outer ones.
        for entry in &self.active_arguments[..target.arguments] {
            if let super::preparation::Preparation::Reservation(pending) = entry {
                let place = pending.address.place.as_ref().expect("reserved address");
                let mut places = self.physical(place);
                places.extend(self.place_validity(place).places());
                if places.iter().any(&escapes) {
                    return Err(Diagnostic::new(
                        span,
                        "B003",
                        "reserved address would outlive its owner at loop exit",
                    ));
                }
            }
        }
        for position in self.active_arguments[..target.arguments]
            .iter()
            .flat_map(super::preparation::Preparation::positions)
            .chain(&self.active_values[..target.values])
        {
            if self
                .retained_places([position.clone()])
                .iter()
                .any(&escapes)
            {
                return Err(Diagnostic::new(
                    span,
                    "B003",
                    "prepared borrow would outlive its owner at loop exit",
                ));
            }
        }
        let boundary = target.entry.cleanup_regions.len();
        let preparations = (target.arguments, target.values);
        let local_owners = target
            .entry
            .locals
            .keys()
            .copied()
            .collect::<std::collections::BTreeSet<_>>();
        let temporary_owners = target
            .entry
            .temporaries
            .keys()
            .copied()
            .collect::<std::collections::BTreeSet<_>>();
        let result = value.map_or_else(Borrowing::default, Clone::clone);
        let output = value.is_some().then_some(target.id);
        let (mut memory, borrowing) =
            self.cleanup_edge(boundary, span, &result, live, preparations)?;
        memory.cleanup_regions.truncate(boundary);
        memory.locals.retain(|id, _| local_owners.contains(id));
        memory
            .temporaries
            .retain(|owner, _| temporary_owners.contains(owner) || Some(*owner) == output);
        if let Some(output) = output.and_then(|owner| memory.temporaries.get_mut(&owner)) {
            output.borrowing = borrowing.clone();
        }
        // A jump keeps current values, not the history of evaluated operands
        // from prior iterations. Frozen children and pending outer addresses
        // remain explicit roots; their referent dependencies are retained too.
        memory.retain_current(
            self.loop_preparations(preparations.0, preparations.1),
            &borrowing,
        );
        Ok(Exit { memory, borrowing })
    }

    fn loop_preparations(
        &self,
        arguments: usize,
        values: usize,
    ) -> Vec<crate::ir::capabilities::Position> {
        let mut roots = self.active_values[..values].to_vec();
        for entry in &self.active_arguments[..arguments] {
            match entry {
                super::preparation::Preparation::Actual {
                    positions,
                    evaluated,
                } => {
                    roots.extend(positions.iter().chain(evaluated).cloned());
                }
                super::preparation::Preparation::Reservation(pending) => {
                    roots.extend(pending.address.borrowing.positions().cloned());
                    if let Some(Place {
                        root: PlaceRoot::Through { positions, .. },
                        ..
                    }) = &pending.address.place
                    {
                        roots.extend(positions.iter().cloned());
                    }
                }
            }
        }
        roots
    }

    fn solve_loop(
        &mut self,
        id: Span,
        syntax_condition: Option<&ast::Expr>,
        syntax_body: &ast::Block,
        expected: Option<&Ty>,
        required: bool,
    ) -> Result<CheckedLoop> {
        let local_count = self.locals.len();
        let mut entry = self.snapshot();
        entry.retain_current(
            self.loop_preparations(self.active_arguments.len(), self.active_values.len()),
            &Borrowing::default(),
        );
        let mut header = entry.clone();
        let accesses = self.proofs.accesses.len();
        let outgoing = self.proofs.outgoing.len();
        let warnings = self.warnings.len();
        // Inner replay must not leave provisional jumps in any enclosing loop.
        let enclosing = self.controls.clone();
        loop {
            // Diagnostics describe source statements, not provisional replays.
            self.warnings.truncate(warnings);
            self.proofs.accesses.truncate(accesses);
            self.proofs.outgoing.truncate(outgoing);
            self.controls = enclosing.clone();
            self.controls.push(Target {
                id,
                while_loop: syntax_condition.is_some(),
                hypothetical: false,
                entry: entry.clone(),
                depth: self.depth,
                arguments: self.active_arguments.len(),
                values: self.active_values.len(),
                expected: expected.cloned(),
                required,
                ty: None,
                breaks: vec![],
                continues: vec![],
            });
            let revision = (self.loans.revision(), self.inference.revision());
            self.locals.truncate(local_count);
            self.restore(header.clone());
            let condition = syntax_condition
                .map(|syntax| {
                    self.check_bool_region(
                        syntax,
                        "condition temporaries are destroyed before the loop body or exit",
                    )
                })
                .transpose()?;
            let condition_continues = condition
                .as_ref()
                .is_none_or(|value| self.program.inhabited(&value.ty));
            let index = self.controls.len() - 1;
            let mut exits = vec![];
            if syntax_condition.is_some() && condition_continues {
                let live = self.flow.exits[&id].clone();
                exits.push(self.jump_memory(index, &live, None, id)?);
            }
            let body = if condition_continues {
                self.block(syntax_body, Some(&Ty::Unit))?
            } else {
                let scope = self.hypothetical();
                let mut body = self.block(syntax_body, Some(&Ty::Unit))?;
                self.finish_hypothetical(scope, &mut body, id)?;
                body
            };
            let mut backedges = vec![entry.clone()];
            if condition_continues && body.ty != Ty::Never {
                let live = self.flow.headers[&id].clone();
                backedges.push(self.jump_memory(index, &live, None, id)?.memory);
            }
            let target = self.controls.pop().expect("current loop");
            backedges.extend(target.continues);
            self.join(&entry, &backedges, id, &[], None);
            let next = self.snapshot();
            if next != header || (self.loans.revision(), self.inference.revision()) != revision {
                header = next;
                continue;
            }
            exits.extend(target.breaks);
            let ty = if exits.is_empty() {
                Ty::Never
            } else if syntax_condition.is_some() {
                Ty::Unit
            } else {
                self.inference.ty(&target.ty.expect("loop break type"))
            };
            let paths = exits
                .iter()
                .map(|exit| exit.memory.clone())
                .collect::<Vec<_>>();
            let values = exits
                .iter()
                .map(|exit| Some(&exit.borrowing))
                .collect::<Vec<_>>();
            let borrowing = self.join(&entry, &paths, id, &values, Some(&ty));
            return Ok(CheckedLoop {
                condition,
                body,
                ty,
                borrowing,
            });
        }
    }
}
