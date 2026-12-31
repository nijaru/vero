use super::*;

impl Checker<'_> {
    pub(super) fn register_deque(&mut self) {
        use DequeOp::*;
        use ParamIntent::{Mut, Read};

        let elem = Type::Param(0);
        let deque = Type::Deque(Box::new(elem.clone()));
        let option = Type::Option(Box::new(elem.clone()));
        for (name, op, intent, ret) in [
            ("pop_front", PopFront, Mut, option.clone()),
            ("pop_back", PopBack, Mut, option.clone()),
            ("front", Front, Read, option.clone()),
            ("back", Back, Read, option),
            ("inspect_front", InspectFront, Read, Type::CaptureAddress),
            ("inspect_back", InspectBack, Read, Type::CaptureAddress),
            ("clear", Clear, Mut, Type::Void),
        ] {
            let id = self.register_container_intrinsic(
                name,
                deque.clone(),
                Some("T"),
                vec![("self", intent, deque.clone())],
                ret,
                None,
                vec![],
                BuiltinOp::Deque(op),
            );
            let function = &mut self.checked.functions[id.0];
            if matches!(op, Front | Back | PopFront | PopBack) {
                function
                    .from_sources
                    .push(DependencySource::inherited(0, vec![]));
            }
            if matches!(op, Front | Back) {
                function.generics.params[0].bounds.push(TraitRef {
                    trait_id: self.checked.builtins.copy_trait,
                    args: vec![],
                });
            }
            if matches!(op, InspectFront | InspectBack) {
                function.project_item(elem.clone(), false);
            }
        }
    }
}
