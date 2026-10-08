use super::{
    Names,
    types::{Origins, Position},
};
use crate::{
    ast,
    ir::{CheckedProgram, Ty},
    source::{Diagnostic, Result, Span},
};
use std::cell::RefCell;

const MAX_EXPANDED_NODES: usize = 65_536;

pub(super) struct Definition<'a> {
    pub module: usize,
    pub name: &'a str,
    pub ty: &'a ast::TypeExpr,
}

#[derive(Clone)]
enum State {
    Unresolved,
    Resolving,
    Resolved(Ty),
}

// Aliases elaborate to ordinary types before body checking. They never add a
// nominal identity, runtime value, or alternate path through the checked IR.
pub(super) struct Aliases<'a> {
    definitions: Vec<Definition<'a>>,
    states: RefCell<Vec<State>>,
}

impl<'a> Aliases<'a> {
    pub fn new(definitions: Vec<Definition<'a>>) -> Self {
        let states = RefCell::new(vec![State::Unresolved; definitions.len()]);
        Self {
            definitions,
            states,
        }
    }
}

impl Names<'_> {
    pub(super) fn alias_type(&self, program: &CheckedProgram, id: usize, span: Span) -> Result<Ty> {
        match self.aliases.states.borrow()[id].clone() {
            State::Resolved(ty) => return Ok(ty),
            State::Resolving => {
                return Err(Diagnostic::new(
                    span,
                    "T001",
                    "recursive type alias expansion",
                ));
            }
            State::Unresolved => {}
        }
        self.aliases.states.borrow_mut()[id] = State::Resolving;
        let definition = &self.aliases.definitions[id];
        let ty = self.type_in(
            program,
            definition.module,
            definition.ty,
            &mut Origins::closed(),
            Position::Declaration,
        )?;
        // A short alias DAG can otherwise allocate an exponential expanded
        // tree. Bound elaboration size, not alias-chain or nominal recursion depth.
        let mut nodes = 0;
        let mut pending = vec![&ty];
        while let Some(node) = pending.pop() {
            nodes += 1;
            if nodes > MAX_EXPANDED_NODES {
                return Err(Diagnostic::new(
                    span,
                    "T010",
                    "type alias expansion exceeds the compiler type-size limit",
                ));
            }
            match node {
                Ty::Reference { referent, .. } | Ty::List(referent) => pending.push(referent),
                Ty::Result(ok, error) => pending.extend([ok.as_ref(), error.as_ref()]),
                _ => {}
            }
        }
        self.aliases.states.borrow_mut()[id] = State::Resolved(ty.clone());
        Ok(ty)
    }

    pub(super) fn resolve_aliases(&self, program: &CheckedProgram) -> Result<()> {
        for (id, definition) in self.aliases.definitions.iter().enumerate() {
            let ty = self.alias_type(program, id, definition.ty.span)?;
            if self.is_public(definition.module, definition.name) {
                self.public_type(program, &ty, definition.ty.span)?;
            }
        }
        Ok(())
    }

    pub(super) fn check_aliases(&self, program: &CheckedProgram) -> Result<()> {
        for (id, definition) in self.aliases.definitions.iter().enumerate() {
            let ty = self.alias_type(program, id, definition.ty.span)?;
            super::types::supported(program, &ty, definition.ty.span)?;
        }
        Ok(())
    }
}
