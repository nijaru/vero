use super::{Access, LoanId, Loans, Site, Target};
use crate::ir::{CheckedProgram, PointerContract, Signature, capabilities::Port};
use std::borrow::Cow;

// This is a schema identity, not a capability or a dynamically recovered target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Interface {
    Function(usize),
    Pointer(Box<PointerContract>),
}

impl Interface {
    fn signature<'a>(&'a self, program: &'a CheckedProgram) -> Cow<'a, Signature> {
        match self {
            Self::Function(function) => Cow::Borrowed(&program.signatures[*function]),
            Self::Pointer(contract) => Cow::Owned(Signature::pointer(contract)),
        }
    }
}

// Permissions belong to current evaluation-point values, never this site tag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Output {
    interface: Interface,
    port: Port,
}

impl Loans {
    pub fn issue_output(
        &mut self,
        site: Site,
        access: Access,
        target: Option<Target>,
        dependencies: impl IntoIterator<Item = LoanId>,
        interface: (Interface, Port),
    ) -> LoanId {
        let id = self.issue(site, access, target, dependencies);
        let output = Output {
            interface: interface.0,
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
            let Some(output) = &loan.output else { continue };
            let signature = output.interface.signature(program);
            let leaf = match &output.port {
                Port::Result(path) => program
                    .borrow_components(&signature.result)
                    .into_iter()
                    .find_map(|(component, leaf)| (component == *path).then_some(leaf)),
                Port::Slot(incoming) => program.writable_slots(&signature).remove(incoming),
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
