use super::{
    Names,
    types::{Origins, Position},
};
use crate::{
    ast,
    ir::{
        CheckedProgram, Ty,
        origins::{Bounds, Origin, Owner},
    },
    source::{Diagnostic, Result, Span},
};
use std::cell::RefCell;

const MAX_EXPANDED_NODES: usize = 65_536;

pub(super) struct Definition<'a> {
    pub module: usize,
    pub name: &'a str,
    pub ty: &'a ast::TypeExpr,
    pub bounds: &'a [ast::OriginBound],
    pub origins: &'a [ast::OriginExpr],
}

#[derive(Clone)]
pub(super) struct Expansion {
    pub ty: Ty,
    pub requirements: Bounds,
}

impl Expansion {
    pub fn instantiate(&self, program: &CheckedProgram, id: usize, arguments: &[Origin]) -> Self {
        let owner = Owner::Alias(id);
        let replace = |origin| match origin {
            Origin::Parameter {
                owner: declaration,
                index,
            } if declaration == owner => arguments[index],
            other => other,
        };
        let mut requirements = Bounds::default();
        for (longer, shorter) in self.requirements.iter() {
            requirements.require(replace(longer), replace(shorter));
        }
        Self {
            ty: program.instantiate(&self.ty, owner, arguments),
            requirements,
        }
    }
}

#[derive(Clone)]
enum State {
    Unresolved,
    Resolving,
    Resolved(Expansion),
}

// Only declaration templates retain alias parameters. Every use substitutes
// them away and checks its obligations before the canonical type is consumed.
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
    pub(super) fn alias_template(
        &self,
        program: &CheckedProgram,
        id: usize,
        span: Span,
    ) -> Result<Expansion> {
        match self.aliases.states.borrow()[id].clone() {
            State::Resolved(expansion) => return Ok(expansion),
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
        // A fresh declaration scope owns nested alias obligations; resolving
        // a template never changes the caller's origin/elision context.
        let mut scope = Origins::declaration(Owner::Alias(id), definition.origins)?;
        let mut requirements = scope.bounds(definition.bounds)?;
        let ty = self.type_in(
            program,
            definition.module,
            definition.ty,
            &mut scope,
            Position::Declaration,
        )?;
        for (longer, shorter) in scope.requirements.iter() {
            requirements.require(longer, shorter);
        }
        // Bound expanded size: a short alias DAG can otherwise allocate an
        // exponential tree, independently of alias-chain or nominal depth.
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
        let expansion = Expansion { ty, requirements };
        self.aliases.states.borrow_mut()[id] = State::Resolved(expansion.clone());
        Ok(expansion)
    }

    pub(super) fn resolve_aliases(&self, program: &CheckedProgram) -> Result<()> {
        for (id, definition) in self.aliases.definitions.iter().enumerate() {
            let expansion = self.alias_template(program, id, definition.ty.span)?;
            if self.is_public(definition.module, definition.name) {
                self.public_type(program, &expansion.ty, definition.ty.span)?;
            }
        }
        Ok(())
    }

    pub(super) fn check_aliases(&self, program: &CheckedProgram) -> Result<()> {
        for (id, definition) in self.aliases.definitions.iter().enumerate() {
            let expansion = self.alias_template(program, id, definition.ty.span)?;
            super::types::supported(program, &expansion.ty, definition.ty.span)?;
        }
        Ok(())
    }
}
