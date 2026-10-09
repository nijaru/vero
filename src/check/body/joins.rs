use super::{FunctionChecker, capabilities::Frame, memory};
use crate::ir::{borrowing::Borrowing, capabilities::Position};
use crate::source::Span;
use std::collections::BTreeSet;

impl FunctionChecker<'_> {
    pub(super) fn join(
        &mut self,
        before: &memory::Snapshot,
        paths: &[memory::Snapshot],
        span: Span,
        values: &[Option<&Borrowing>],
    ) -> Borrowing {
        assert!(
            values.is_empty() || values.len() == paths.len(),
            "synchronized values and storage"
        );
        let mut value = Borrowing::default();
        let mut frames = paths
            .iter()
            .map(|path| path.capabilities.clone())
            .collect::<Vec<_>>();
        for (index, borrowing) in values.iter().enumerate() {
            let Some(borrowing) = borrowing else {
                continue;
            };
            value.merge(borrowing);
            for (path, _) in borrowing.components() {
                let position = Position::Expression(span, path.to_vec());
                let sources = borrowing
                    .positions_at(path)
                    .cloned()
                    .collect::<BTreeSet<_>>();
                assert!(!sources.is_empty(), "continuing result value");
                frames[index].copy(position.clone(), &sources);
                value.locate(path, [position]);
            }
        }
        self.restore(before.clone());
        let Some((first, rest)) = paths.split_first() else {
            return value;
        };
        for (id, state) in &mut self.states {
            *state = first.locals[id].clone();
            for path in rest {
                let after = &path.locals[id];
                state.alive &= after.alive;
                state.moved |= after.moved;
                state.borrowing.merge(&after.borrowing);
            }
        }
        self.incoming_contents.clear();
        self.temporary_contents.clear();
        for path in paths {
            self.cleanup_regions.merge(&path.cleanup_regions);
            for (address, contents) in &path.incoming {
                self.incoming_contents
                    .entry(address.clone())
                    .or_default()
                    .merge(contents);
            }
            for (owner, contents) in &path.temporaries {
                self.temporary_contents
                    .entry(*owner)
                    .and_modify(|state| state.borrowing.merge(&contents.borrowing))
                    .or_insert_with(|| contents.clone());
            }
        }
        self.capabilities = Frame::join(&frames);
        value
    }
}
