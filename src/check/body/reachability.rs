use super::{FunctionChecker, memory::Snapshot};
use crate::check::inference::OriginCheckpoint;
use crate::{
    ir,
    ir::origins::Origin,
    source::{Result, Span},
};
use std::collections::BTreeSet;

pub(super) struct Hypothetical {
    memory: Snapshot,
    inference: OriginCheckpoint,
    applications: BTreeSet<(Span, Origin)>,
    outgoing: usize,
    bindings: usize,
    arguments: usize,
    values: usize,
    controls: Vec<super::control::Target>,
}

impl FunctionChecker<'_> {
    pub(super) fn hypothetical(&mut self) -> Hypothetical {
        let controls = self.controls.clone();
        for target in &mut self.controls {
            target.hypothetical = true;
        }
        let bindings = self.hypothetical_bindings.len();
        self.hypothetical_bindings.push(BTreeSet::new());
        Hypothetical {
            bindings,
            memory: self.snapshot(),
            inference: self.inference.origin_checkpoint(),
            applications: self.inferred_applications.clone(),
            outgoing: self.proofs.outgoing.len(),
            arguments: self.active_arguments.len(),
            values: self.active_values.len(),
            controls,
        }
    }

    pub(super) fn finish_hypothetical(
        &mut self,
        scope: Hypothetical,
        body: &mut ir::Block,
        span: Span,
    ) -> Result<()> {
        self.validate_inference(span)?;
        // Validate new applications without prematurely finalizing outer ones.
        self.resolve_applications(Some(&scope.applications))?;
        self.inference.validate_types(
            self.program,
            &self.program.signatures[self.function],
            Some(&scope.inference),
            true,
        )?;
        self.finish_hypothetical_locals(&scope);
        self.inference.finish(&mut [], body);
        self.restore_hypothetical(scope);
        Ok(())
    }

    pub(super) fn finish_hypothetical_operands<'a>(
        &mut self,
        scope: Hypothetical,
        values: impl IntoIterator<Item = &'a mut ir::Expr>,
        span: Span,
    ) -> Result<()> {
        self.validate_inference(span)?;
        self.resolve_applications(Some(&scope.applications))?;
        self.inference.validate_types(
            self.program,
            &self.program.signatures[self.function],
            Some(&scope.inference),
            true,
        )?;
        self.finish_hypothetical_locals(&scope);
        self.inference.finish_operands(&mut [], values);
        self.restore_hypothetical(scope);
        Ok(())
    }

    fn finish_hypothetical_locals(&mut self, scope: &Hypothetical) {
        assert_eq!(
            self.hypothetical_bindings.len(),
            scope.bindings + 1,
            "nested hypothetical binding scope"
        );
        // Joins may have removed these storage states already. Canonicalize
        // every declaration activated in this scope before discarding its
        // conditional origin links, not just states surviving its last join.
        for &id in &self.hypothetical_bindings[scope.bindings] {
            self.locals[id].ty = self.inference.ty(&self.locals[id].ty);
        }
    }

    fn restore_hypothetical(&mut self, scope: Hypothetical) {
        assert_eq!(
            self.hypothetical_bindings.len(),
            scope.bindings + 1,
            "nested hypothetical binding scope"
        );
        self.hypothetical_bindings.pop();
        self.restore(scope.memory);
        self.inference.restore_origins(scope.inference);
        self.inferred_applications = scope.applications;
        self.proofs.outgoing.truncate(scope.outgoing);
        self.active_arguments.truncate(scope.arguments);
        self.active_values.truncate(scope.values);
        self.controls = scope.controls;
        // Lexical IDs and checked access obligations remain: unreachable source
        // must still satisfy ordinary type, ownership, and access rules.
    }
}

#[cfg(test)]
mod tests {
    use crate::ir::{Ty, origins::Origin};

    #[test]
    fn hypothetical_nested_bindings_keep_canonical_types_after_storage_joins() {
        let program = crate::check_source(
            r#"
struct Token[origin a]{}
fn f(r:Result[never,i64],flag:bool)->i64 {
    match r {
        Ok(n)=>{
            if flag {
                let t:Token[origin _]=Token[origin static]{}
                let _=t
            }else{()}
            0
        },
        Err(n)=>{n}
    }
}
fn main()->i64{0}
"#,
        )
        .unwrap();
        let function = program
            .signatures
            .iter()
            .position(|signature| signature.name == "f")
            .unwrap();
        for name in ["t", "_"] {
            let local = program.functions[function]
                .locals
                .iter()
                .find(|local| local.name == name)
                .unwrap();
            let Ty::Record(_, origins) = &local.ty else {
                panic!("Token binding")
            };
            assert_eq!(
                origins.as_slice(),
                &[crate::ir::parameters::Argument::Origin(Origin::Static)],
                "{name}"
            );
        }
    }
}
