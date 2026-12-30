use super::*;

impl Checker<'_> {
    pub(super) fn register_arena(&mut self) {
        use ArenaOp::*;
        use ParamIntent::{Mut, Read, Take};

        // The allocation signatures name only the arena as a result origin.
        // Storage validation therefore rejects items with an independent loan.
        let b = self.checked.builtins;
        let error = Type::Enum(b.allocation_error_enum, vec![]);
        let elem = Type::Param(0);
        let owner = Type::ArenaVal(Box::new(elem.clone()));
        for (name, op, generic, inputs, ret, error, from) in [
            (
                "new",
                New,
                None,
                vec![("capacity", Read, Type::Int)],
                Type::Arena,
                Some(error.clone()),
                vec![],
            ),
            (
                "alloc_recover",
                AllocRecover,
                Some("T"),
                vec![("self", Read, Type::Arena), ("value", Take, elem.clone())],
                owner.clone(),
                Some(self.allocation_refusal(elem.clone())),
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
        let mut f = io::io_function(
            "alloc",
            io::params(&[("self", Read, Type::Arena), ("value", Take, elem)]),
            owner,
            Some(error),
        );
        f.inherent_on = Some(Type::Arena);
        f.from_sources = vec![DependencySource::broad(0)];
        f.generics = io::binder("T", vec![io::trait_ref(b.storable_trait)]);
        self.check_io_body(
            &mut f,
            "fn body() { return self.alloc_recover(take value) catch (err, _) => fail err }",
        );
        self.push_io_function(f);
    }
}
