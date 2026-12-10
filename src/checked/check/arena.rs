use super::*;

impl Checker<'_> {
    pub(super) fn register_arena(&mut self) {
        use ArenaOp::*;
        use ParamIntent::{Mut, Read, Take};

        // The allocation signatures name only the arena as a result origin.
        // Storage validation therefore rejects items with an independent loan.
        let elem = Type::Param(0);
        let owner = Type::ArenaVal(Box::new(elem.clone()));
        for (name, op, generic, inputs, ret, error, from) in [
            (
                "new",
                New,
                None,
                vec![("capacity", Read, Type::Int)],
                Type::Arena,
                None,
                vec![],
            ),
            (
                "alloc",
                Alloc,
                Some("T"),
                vec![("self", Read, Type::Arena), ("v", Take, elem.clone())],
                owner.clone(),
                None,
                vec![DependencySource::broad(0)],
            ),
            (
                "try_alloc",
                TryAlloc,
                Some("T"),
                vec![("self", Read, Type::Arena), ("v", Take, elem.clone())],
                owner,
                Some(self.allocation_refusal(elem)),
                vec![DependencySource::broad(0)],
            ),
            (
                "reset",
                Reset,
                None,
                vec![("self", Mut, Type::Arena)],
                Type::Void,
                None,
                vec![],
            ),
        ] {
            self.register_container_intrinsic(
                name,
                Type::Arena,
                generic,
                inputs,
                ret,
                error,
                from,
                BuiltinOp::Arena(op),
            );
        }
    }
}
