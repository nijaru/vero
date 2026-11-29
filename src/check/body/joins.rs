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
        value_ty: Option<&crate::ir::Ty>,
    ) -> Borrowing {
        assert!(
            values.is_empty() || values.len() == paths.len(),
            "synchronized values and storage"
        );
        // Lazy canonical incoming storage still exists on an untouched branch.
        // Materialize its typed unknown state before joining, rather than let
        // the one observed write establish an unconditional tag.
        let addresses = paths
            .iter()
            .flat_map(|path| path.incoming.keys().cloned())
            .collect::<BTreeSet<_>>();
        let mut normalized = Vec::with_capacity(paths.len());
        for path in paths {
            self.restore(path.clone());
            for address in &addresses {
                self.seed_incoming(address);
            }
            normalized.push(self.snapshot());
        }
        let paths = normalized.as_slice();
        let mut value = Borrowing::default();
        let mut first_value = true;
        let mut frames = paths
            .iter()
            .map(|path| path.capabilities.clone())
            .collect::<Vec<_>>();
        for (index, borrowing) in values.iter().enumerate() {
            let Some(borrowing) = borrowing else {
                continue;
            };
            self.restore(paths[index].clone());
            if let Some(ty) = value_ty {
                self.capture_referents(ty, borrowing, span, false);
            }
            frames[index] = self.capabilities.clone();
            if first_value {
                value = (*borrowing).clone();
                first_value = false;
            } else {
                value.merge(borrowing);
            }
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
            // Only continuing, noninitialized alternatives can explain a move.
            state.moved_at = paths
                .iter()
                .flat_map(|snapshot| {
                    snapshot.locals[id]
                        .moved_at
                        .iter()
                        .filter(|(fields, _)| {
                            !snapshot.locals[id].alive
                                || !snapshot
                                    .capabilities
                                    .node_initialization(&crate::ir::Place {
                                        root: crate::ir::PlaceRoot::Local(*id),
                                        fields: (*fields).clone(),
                                    })
                                    .is_initialized()
                        })
                        .map(|(fields, span)| (fields.clone(), *span))
                })
                .collect();
            let mut saw_owner = state.may_own(*id, &first.capabilities);
            if !saw_owner {
                state.borrowing = Borrowing::default();
            }
            for path in rest {
                let after = &path.locals[id];
                state.alive &= after.alive;
                if state.case_targets != after.case_targets {
                    state.case_targets = None;
                }
                if after.may_own(*id, &path.capabilities) {
                    if saw_owner {
                        state.borrowing.merge(&after.borrowing);
                    } else {
                        state.borrowing = after.borrowing.clone();
                        saw_owner = true;
                    }
                }
            }
        }
        self.members = first.members.clone();
        for path in rest {
            assert_eq!(
                self.members.len(),
                path.members.len(),
                "same active member binders at a join"
            );
            for (member, after) in self.members.iter_mut().zip(&path.members) {
                assert_eq!(member.scope, after.scope, "same captured member");
                member.borrowing.merge(&after.borrowing);
            }
        }
        self.incoming_contents.clear();
        self.temporary_contents.clear();
        for path in paths {
            self.cleanup_regions.merge(&path.cleanup_regions);
            for (address, contents) in &path.incoming {
                self.incoming_contents
                    .entry(address.clone())
                    .and_modify(|stored| stored.merge(contents))
                    .or_insert_with(|| contents.clone());
            }
            for (owner, contents) in &path.temporaries {
                self.temporary_contents
                    .entry(*owner)
                    .and_modify(|state| state.borrowing.merge(&contents.borrowing))
                    .or_insert_with(|| contents.clone());
            }
        }
        self.capabilities = Frame::join(&frames, |index, position| {
            let snapshot = &paths[index];
            // A referent observation cannot exist when its enclosing pointer
            // payload is absent. Missing DATA alone is not such evidence.
            let mut owner = position;
            while let Position::Referent(parent, _) = owner {
                owner = parent;
            }
            let contents = match owner {
                Position::OrderedMember(base, ordinal, _) => {
                    return snapshot.absent_ordered_member(base, *ordinal);
                }
                Position::Local(local, path) => {
                    let Some(state) = snapshot.locals.get(local) else {
                        return false;
                    };
                    if !state.may_own(*local, &snapshot.capabilities) {
                        return true;
                    }
                    Some((&state.borrowing, path))
                }
                Position::Member(scope, path) => snapshot
                    .members
                    .iter()
                    .find(|member| member.scope == *scope)
                    .map(|member| (&member.borrowing, path)),
                Position::Incoming(incoming, path) => snapshot
                    .incoming
                    .get(incoming)
                    .map(|contents| (contents, path)),
                Position::Temporary(owner, path) => snapshot
                    .temporaries
                    .get(owner)
                    .map(|state| (&state.borrowing, path)),
                Position::Expression(owner, path) if *owner == span => values
                    .get(index)
                    .and_then(|value| *value)
                    .map(|contents| (contents, path)),
                // Missing frozen/prepared/exit roles have no current owner
                // context here. They are unknown, not verified inactive values.
                _ => None,
            };
            let owned_place = match owner {
                Position::Local(local, path) => Some(crate::ir::Place {
                    root: crate::ir::PlaceRoot::Local(*local),
                    fields: path.clone(),
                }),
                Position::Temporary(span, path) => Some(crate::ir::Place {
                    root: crate::ir::PlaceRoot::Temporary(*span),
                    fields: path.clone(),
                }),
                _ => None,
            };
            owned_place.is_some_and(|place| !snapshot.capabilities.may_own_place(&place))
                || contents.is_some_and(|(contents, path)| !contents.may_contain(path))
        });
        value
    }
}
