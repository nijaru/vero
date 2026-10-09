//! Owner uses precede expiration; surviving DATA is validated after effects.
use super::{FunctionChecker, Owner};
use crate::source::{Result, Span};

impl FunctionChecker<'_> {
    pub(in crate::check::body) fn cleanup_owners(
        &mut self,
        owners: impl IntoIterator<Item = Owner>,
        exit: Span,
        continuing: bool,
    ) -> Result<()> {
        for owner in owners {
            if continuing {
                self.cleanup_owner(&owner, exit)?;
            }
            match owner {
                Owner::Local(id) => {
                    self.states
                        .get_mut(&id)
                        .expect("registered local owner")
                        .alive = false;
                }
                Owner::Temporary(source) => {
                    self.temporary_contents.remove(&source);
                }
            }
        }
        Ok(())
    }

    pub(in crate::check::body) fn end_cleanup_region(
        &mut self,
        exit: Span,
        continuing: bool,
    ) -> Result<()> {
        let owners = self.cleanup_regions.pop();
        self.cleanup_owners(owners.into_iter().rev(), exit, continuing)?;
        if continuing {
            self.validate_cleanup_retention(exit)?;
        }
        Ok(())
    }

    pub(in crate::check::body) fn validate_cleanup_retention(&self, exit: Span) -> Result<()> {
        let mut positions = self.held_positions();
        positions.extend(self.retained_positions(self.active_arguments.iter().cloned()));
        // Hooks may have written a surviving caller slot. Follow its current
        // contents after expiration, not only the sources seen before cleanup.
        for position in positions {
            for place in &self.capabilities.value(&position).places {
                self.available(place, exit)?;
            }
        }
        Ok(())
    }
}
