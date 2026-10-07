use crate::ir::{Function, loans::LoanId};
use crate::source::{Diagnostic, Result, Span};
use std::collections::BTreeSet;

pub(super) struct Access {
    pub retained: LoanId,
    pub accessed: Vec<LoanId>,
    pub span: Span,
}

#[derive(Default)]
pub(super) struct Proofs {
    pub inputs: BTreeSet<LoanId>,
    pub returns: Vec<Vec<LoanId>>,
    pub accesses: Vec<Access>,
}

pub(super) struct Draft {
    pub function: Function,
    pub proofs: Proofs,
}

impl Draft {
    fn accesses_valid(&self, published: &[bool]) -> bool {
        self.proofs.accesses.iter().all(|access| {
            access.accessed.iter().all(|&loan| {
                self.function
                    .loans
                    .permits(access.retained, loan, Some(published))
            })
        })
    }

    fn proves_transport(&self, published: &[bool]) -> bool {
        !self.proofs.returns.is_empty()
            && self.proofs.returns.iter().all(|roots| {
                !roots.is_empty()
                    && roots.iter().all(|&loan| {
                        self.function.loans.derived_from_inputs(
                            loan,
                            &self.proofs.inputs,
                            published,
                        )
                    })
            })
    }
}

pub(super) fn publish(mut drafts: Vec<Draft>) -> Result<Vec<Function>> {
    let mut published = vec![false; drafts.len()];
    loop {
        let mut changed = false;
        for (id, draft) in drafts.iter().enumerate() {
            // A function cannot use its own promised output to validate the
            // accesses needed to establish that promise. Recursive facts must
            // be grounded in already checked guarantees.
            if !published[id]
                && draft.accesses_valid(&published)
                && draft.proves_transport(&published)
            {
                published[id] = true;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    for (id, draft) in drafts.iter_mut().enumerate() {
        for access in &draft.proofs.accesses {
            if !access.accessed.iter().all(|&loan| {
                draft
                    .function
                    .loans
                    .permits(access.retained, loan, Some(&published))
            }) {
                return Err(Diagnostic::new(
                    access.span,
                    "B002",
                    "live loan prevents conflicting storage access; outgoing authority is unverified",
                ));
            }
        }
        draft.function.exclusive_output_from_inputs = published[id];
    }
    Ok(drafts.into_iter().map(|draft| draft.function).collect())
}
