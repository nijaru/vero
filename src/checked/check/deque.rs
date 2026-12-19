use super::*;

impl Checker<'_> {
    pub(super) fn register_deque(&mut self) {
        use DequeOp::*;
        use ParamIntent::{Mut, Read, Take};

        let elem = Type::Param(0);
        let deque = Type::Deque(Box::new(elem.clone()));
        let option = Type::Option(Box::new(elem.clone()));
        for (name, op, intent, ret) in [
            ("len", Len, Read, Type::Int),
            ("is_empty", IsEmpty, Read, Type::Bool),
            ("push_front", PushFront, Mut, Type::Void),
            ("push_back", PushBack, Mut, Type::Void),
            ("try_push_front", TryPushFront, Mut, Type::Void),
            ("try_push_back", TryPushBack, Mut, Type::Void),
            ("pop_front", PopFront, Mut, option.clone()),
            ("pop_back", PopBack, Mut, option.clone()),
            ("front", Front, Read, option.clone()),
            ("back", Back, Read, option),
            ("inspect_front", InspectFront, Read, Type::CaptureAddress),
            ("inspect_back", InspectBack, Read, Type::CaptureAddress),
            ("clear", Clear, Mut, Type::Void),
        ] {
            let mut inputs = vec![("self", intent, deque.clone())];
            if matches!(op, PushFront | PushBack | TryPushFront | TryPushBack) {
                inputs.push(("item", Take, elem.clone()));
            }
            let error = matches!(op, TryPushFront | TryPushBack)
                .then(|| self.allocation_refusal(elem.clone()));
            self.register_container_intrinsic(
                name,
                deque.clone(),
                Some("T"),
                inputs,
                ret,
                error,
                vec![],
                BuiltinOp::Deque(op),
            );
            let function = self.checked.functions.last_mut().unwrap();
            if matches!(op, Front | Back) {
                function.generics.params[0].bounds.push(TraitRef {
                    trait_id: self.checked.builtins.copy_trait,
                    args: vec![],
                });
            }
            if matches!(op, InspectFront | InspectBack) {
                function.accessor = Some(CheckedAccessor {
                    always: false,
                    intent: ProjectionIntent::Read,
                    ty: elem.clone(),
                });
                function.return_ty = Type::Void;
                function.body.ty = Type::Void;
                let address = *function.body.tail.take().unwrap();
                function
                    .body
                    .statements
                    .push(CheckedStmt::YieldIfPresent(address));
            }
        }
    }
}
