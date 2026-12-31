use super::*;

impl Checker<'_> {
    pub(super) fn register_hosted_sync(&mut self) {
        use HostedSyncOp::*;
        use ParamIntent::{Mut, Read, Take};

        let channel_error =
            self.register_sync_enum("ChannelError", &["InvalidCapacity", "Allocation"]);
        let recv_error = self.register_sync_enum("RecvError", &["Cancelled"]);
        let send_error = self.register_sync_enum("SendError", &["Closed", "Cancelled"]);
        let try_recv_error = self.register_sync_enum("TryRecvError", &["Closed", "Empty"]);
        let try_send_error = self.register_sync_enum("TrySendError", &["Closed", "Full"]);
        let elem = Type::Param(0);
        for error_id in [send_error, try_send_error] {
            let err = &mut self.checked.enums[error_id.0];
            err.generics.params.push(GenericParam {
                callable: None,
                name: "T".into(),
                bounds: vec![],
                implicit: false,
                const_ty: None,
                default: None,
            });
            for variant in &mut err.variants {
                variant.payload = VariantPayload::Tuple(vec![elem.clone()]);
            }
        }
        self.checked.builtins.channel_error = channel_error;
        self.checked.builtins.send_error = send_error;
        self.checked.builtins.recv_error = recv_error;
        self.checked.builtins.try_send_error = try_send_error;
        self.checked.builtins.try_recv_error = try_recv_error;

        let handle = |kind| Type::Sync(kind, Box::new(elem.clone()));
        let mutex = handle(SyncKind::Mutex);
        let guard = handle(SyncKind::MutexGuard);
        let channel = handle(SyncKind::Channel);
        let sender = handle(SyncKind::Sender);
        let receiver = handle(SyncKind::Receiver);
        let optional = |ty| Type::Option(Box::new(ty));
        self.register_owner_constructor(
            "Mutex",
            mutex.clone(),
            BuiltinOp::Sync(SyncOp::Hosted(MutexNewRecover)),
        );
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
            "try_send",
            sender.clone(),
            vec![("self", Read, sender.clone()), ("item", Take, elem.clone())],
            Type::Void,
            Some(Type::Enum(try_send_error, vec![elem.clone()])),
            vec![],
            TrySend,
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
            vec![("self", Read, receiver.clone())],
            optional(elem.clone()),
            Some(Type::Enum(recv_error, vec![])),
            vec![],
            Recv,
        );
        method(
            "try_recv",
            receiver.clone(),
            vec![("self", Read, receiver.clone())],
            elem.clone(),
            Some(Type::Enum(try_recv_error, vec![])),
            vec![],
            TryRecv,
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

        for (name, intent) in [("access", Mut), ("inspect", Read)] {
            let id = self.register_container_intrinsic(
                name,
                guard.clone(),
                Some("T"),
                vec![("self", intent, guard.clone())],
                Type::CaptureAddress,
                None,
                vec![],
                BuiltinOp::Sync(SyncOp::Hosted(GuardPayload)),
            );
            self.checked.functions[id.0].project_item(elem.clone(), true);
        }

        let cancelled = self.register_sync_enum("Cancelled", &["Cancelled"]);
        self.checked.builtins.cancelled_enum = cancelled;
        let checkpoint = self.primitive(
            BuiltinOp::Sync(SyncOp::Hosted(Checkpoint)),
            None,
            io::io_function(
                "checkpoint",
                vec![],
                Type::Void,
                Some(Type::Enum(cancelled, vec![])),
            ),
            None,
        );
        self.standard
            .entry("sync")
            .or_default()
            .insert("checkpoint".into(), Declaration::Function(checkpoint));

        let parallelism = self.primitive(
            BuiltinOp::Sync(SyncOp::Hosted(AvailableParallelism)),
            None,
            io::io_function("available_parallelism", vec![], Type::Int, None),
            None,
        );
        self.standard.entry("sync").or_default().insert(
            "available_parallelism".into(),
            Declaration::Function(parallelism),
        );
    }
}
