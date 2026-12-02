//! A sufficient growth proof over selected checked templates, not a source ban.
//! Binder occurrences carry weight when nested under a type constructor. A
//! positive-weight cycle can be repeated indefinitely in the emitted dependency
//! graph. Constants have no binder edge: resets and permutations remain finite.
use super::{calls, expand_types, hook_arguments, recursion::components};
use crate::ir::{CheckedProgram, Ty, origins::Owner};
use std::collections::BTreeSet;

pub(super) struct Growth {
    selected: BTreeSet<usize>,
    offsets: Vec<usize>,
    edges: Vec<Vec<usize>>,
    growing: Vec<(usize, usize)>,
}

impl Growth {
    pub fn new(program: &CheckedProgram) -> Self {
        let mut offsets = vec![0];
        for signature in &program.signatures {
            offsets.push(offsets.last().unwrap() + signature.parameters.types.len());
        }
        Self {
            selected: BTreeSet::new(),
            edges: vec![Vec::new(); *offsets.last().unwrap()],
            offsets,
            growing: Vec::new(),
        }
    }

    pub fn select(
        &mut self,
        program: &CheckedProgram,
        declaration: usize,
        types: &BTreeSet<Ty>,
    ) -> Result<(), String> {
        if !self.selected.insert(declaration) {
            return Ok(());
        }
        for (target, arguments, _) in calls(&program.functions[declaration].body) {
            self.edge(program, declaration, target, arguments);
        }
        for ty in expand_types(program, types.iter().map(Ty::physical).collect())? {
            if let Some(hook) = program.destructor(&ty) {
                self.edge(
                    program,
                    declaration,
                    hook,
                    &hook_arguments(program, hook, &ty),
                );
            }
        }
        let (components, _) = components(&self.edges);
        if self
            .growing
            .iter()
            .any(|&(source, target)| components[source] == components[target])
        {
            return Err(format!(
                "unbounded native instance expansion through call/cleanup dependencies of `{}`",
                program.signatures[declaration].name,
            ));
        }
        // An unknown binder's concrete cleanup may introduce dependencies not
        // expressible in this symbolic graph. Discovery still has independent
        // instance/type budgets; absence of this proof does not assert finiteness.
        Ok(())
    }

    fn edge(&mut self, program: &CheckedProgram, source: usize, target: usize, arguments: &[Ty]) {
        for (index, ty) in arguments.iter().enumerate() {
            let target = self.offsets[target] + index;
            let mut pending = vec![(ty, false)];
            while let Some((ty, nested)) = pending.pop() {
                if let Ty::Parameter(parameter) = ty {
                    assert_eq!(parameter.owner, Owner::Function(source));
                    let projection = program.traits.body_projection(*parameter);
                    let source = self.offsets[source]
                        + projection.map_or(parameter.index, |p| p.slot.subject);
                    self.edges[source].push(target);
                    if nested || projection.is_some() {
                        self.growing.push((source, target));
                    }
                }
                pending.extend(ty.terms().map(|child| (child, true)));
            }
        }
    }
}
