use super::{Access, LoanId, Loans, Site, Target};
use crate::ir::{CheckedProgram, capabilities::Port};

// Typed interface identity for retention/schema validation. Permissions belong
// to current evaluation-point values in the checker, never to this site tag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Output {
    function: usize,
    port: Port,
}

impl Loans {
    pub fn issue_output(
        &mut self,
        site: Site,
        access: Access,
        target: Option<Target>,
        dependencies: impl IntoIterator<Item = LoanId>,
        interface: (usize, Port),
    ) -> LoanId {
        let id = self.issue(site, access, target, dependencies);
        let output = Output {
            function: interface.0,
            port: interface.1,
        };
        if let Some(previous) = &self.entries[id].output {
            assert_eq!(previous, &output, "resolved outgoing interface");
        } else {
            self.entries[id].output = Some(output);
            self.revision += 1;
        }
        id
    }

    pub(super) fn check_outputs(&self, program: &CheckedProgram) {
        for loan in &self.entries {
            let Some(output) = &loan.output else {
                continue;
            };
            assert!(
                output.function < program.functions.len(),
                "resolved output callee"
            );
            let signature = &program.signatures[output.function];
            let leaf = match &output.port {
                Port::Result(path) => program
                    .borrow_components(&signature.result)
                    .into_iter()
                    .find_map(|(component, leaf)| (component == *path).then_some(leaf)),
                Port::Slot(incoming) => {
                    assert_eq!(
                        signature.params[incoming.parameter].passing,
                        crate::ir::Passing::Exclusive,
                        "continuing caller slot"
                    );
                    Some(program.incoming_type(output.function, incoming))
                }
            }
            .expect("resolved outgoing descriptor port");
            assert_eq!(
                leaf.borrow().expect("outgoing descriptor").1,
                loan.access,
                "outgoing port access"
            );
        }
    }
}
