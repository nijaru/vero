use super::*;

impl Checker<'_> {
    pub(super) fn register_deque(&mut self) {
        use DequeOp::*;
        use ParamIntent::{Mut, Read, Take};

        let elem = Type::Param(0);
        let deque = Type::Deque(Box::new(elem.clone()));
        let option = Type::Option(Box::new(elem.clone()));
        for (name, op, intent, ret) in [
            ("new", New, None, deque.clone()),
            ("len", Len, Some(Read), Type::Int),
            ("is_empty", IsEmpty, Some(Read), Type::Bool),
            ("push_front", PushFront, Some(Mut), Type::Void),
            ("push_back", PushBack, Some(Mut), Type::Void),
            ("try_push_front", TryPushFront, Some(Mut), Type::Void),
            ("try_push_back", TryPushBack, Some(Mut), Type::Void),
            ("pop_front", PopFront, Some(Mut), option.clone()),
            ("pop_back", PopBack, Some(Mut), option.clone()),
            ("front", Front, Some(Read), option.clone()),
            ("back", Back, Some(Read), option),
            (
                "inspect_front",
                InspectFront,
                Some(Read),
                Type::CaptureAddress,
            ),
            (
                "inspect_back",
                InspectBack,
                Some(Read),
                Type::CaptureAddress,
            ),
            ("clear", Clear, Some(Mut), Type::Void),
        ] {
            let mut inputs =
                intent.map_or_else(Vec::new, |intent| vec![("self", intent, deque.clone())]);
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
