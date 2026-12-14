use super::*;

impl Checker<'_> {
    pub(super) fn register_hosted_sync(&mut self) {
        use HostedSyncOp::*;
        use ParamIntent::{Mut, Read, Take};

        let channel_error =
            self.register_sync_enum("ChannelError", &["InvalidCapacity", "Allocation"]);
        let recv_error = self.register_sync_enum("RecvError", &["Cancelled"]);
        let send_error = self.register_sync_enum("SendError", &["Closed", "Cancelled"]);
        let elem = Type::Param(0);
        let send = &mut self.checked.enums[send_error.0];
        send.generics.params.push(GenericParam {
            name: "T".into(),
            bounds: vec![],
            implicit: false,
            const_ty: None,
            default: None,
        });
        for variant in &mut send.variants {
            variant.payload = VariantPayload::Tuple(vec![elem.clone()]);
        }
        self.checked.builtins.channel_error = channel_error;
        self.checked.builtins.send_error = send_error;
        self.checked.builtins.recv_error = recv_error;

        let handle = |kind| Type::Sync(kind, Box::new(elem.clone()));
        let mutex = handle(SyncKind::Mutex);
        let guard = handle(SyncKind::MutexGuard);
        let channel = handle(SyncKind::Channel);
        let sender = handle(SyncKind::Sender);
        let receiver = handle(SyncKind::Receiver);
        let optional = |ty| Type::Option(Box::new(ty));
        let mut method = |name, owner, params, ret, err, from, op| {
            self.register_container_intrinsic(
                name,
                owner,
                Some("T"),
                params,
                ret,
                err,
                from,
                BuiltinOp::Sync(SyncOp::Hosted(op)),
            );
        };
        method(
            "new",
            mutex.clone(),
            vec![("v", Take, elem.clone())],
            mutex.clone(),
            None,
            vec![],
            MutexNew,
        );
        method(
            "lock",
            mutex.clone(),
            vec![("self", Read, mutex.clone())],
            guard.clone(),
            None,
            vec![DependencySource::broad(0)],
            Lock,
        );
        method(
            "try_lock",
            mutex.clone(),
            vec![("self", Read, mutex)],
            optional(guard.clone()),
            None,
            vec![DependencySource::broad(0)],
            TryLock,
        );
        method(
            "unlock",
            guard.clone(),
            vec![("self", Take, guard.clone())],
            Type::Void,
            None,
            vec![],
            Unlock,
        );
        method(
            "bounded",
            channel,
            vec![("capacity", Read, Type::Int)],
            Type::Tuple(vec![sender.clone(), receiver.clone()]),
            Some(Type::Enum(channel_error, vec![])),
            vec![],
            Bounded,
        );
        method(
            "send",
            sender.clone(),
            vec![("self", Read, sender.clone()), ("item", Take, elem.clone())],
            Type::Void,
            Some(Type::Enum(send_error, vec![elem.clone()])),
            vec![],
            Send,
        );
        method(
            "clone",
            sender.clone(),
            vec![("self", Read, sender.clone())],
            sender.clone(),
            None,
            vec![],
            CloneSender,
        );
        method(
            "close",
            sender.clone(),
            vec![("self", Take, sender)],
            Type::Void,
            None,
            vec![],
            CloseSender,
        );
        method(
            "recv",
            receiver.clone(),
            vec![("self", Mut, receiver.clone())],
            optional(elem.clone()),
            Some(Type::Enum(recv_error, vec![])),
            vec![],
            Recv,
        );
        method(
            "close",
            receiver.clone(),
            vec![("self", Read, receiver)],
            Type::Void,
            None,
            vec![],
            CloseReceiver,
        );

        for (name, intent, projection) in [
            ("access", Mut, ProjectionIntent::Mut),
            ("entry", Mut, ProjectionIntent::Mut),
            ("inspect", Read, ProjectionIntent::Read),
        ] {
            self.register_container_intrinsic(
                name,
                guard.clone(),
                Some("T"),
                vec![("self", intent, guard.clone())],
                Type::CaptureAddress,
                None,
                vec![],
                BuiltinOp::Sync(SyncOp::Hosted(GuardPayload)),
            );
            let f = self.checked.functions.last_mut().unwrap();
            f.accessor = Some(CheckedAccessor {
                always: name != "access",
                intent: projection,
                ty: elem.clone(),
            });
            f.return_ty = Type::Void;
            f.body.ty = Type::Void;
            f.body
                .statements
                .push(CheckedStmt::YieldIfPresent(*f.body.tail.take().unwrap()));
        }
    }
}
