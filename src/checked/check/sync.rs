use super::*;

pub(super) fn sync_type(kind: SyncKind, args: Vec<Type>, span: Span) -> Result<Type> {
    let [elem] = args
        .try_into()
        .map_err(|_| invalid(span, format!("{} expects one type argument", kind.name())))?;
    Ok(Type::Sync(kind, Box::new(elem)))
}

impl Checker<'_> {
    pub(super) fn register_sync_enum(&mut self, name: &str, variants: &[&str]) -> EnumId {
        let id = EnumId(self.checked.enums.len());
        self.checked.enums.push(CheckedEnum {
            is_view: false,
            name: name.into(),
            is_pub: true,
            is_builtin: true,
            is_hash: false,
            is_copy: true,
            is_clone: true,
            is_equal: true,
            is_order: false,
            is_debug: true,
            generics: GenericParams::default(),
            variants: variants
                .iter()
                .map(|name| CheckedVariant {
                    from: false,
                    name: (*name).into(),
                    payload: VariantPayload::Unit,
                    span: builtin_span(),
                })
                .collect(),
            span: builtin_span(),
        });
        id
    }

    pub(super) fn register_sync(&mut self) {
        use ParamIntent::{Read, Take};
        let mut marker = |name: &str| {
            let id = TraitId(self.checked.traits.len());
            self.checked.traits.push(CheckedTrait {
                name: name.into(),
                is_pub: true,
                is_builtin: true,
                generics: GenericParams::default(),
                supertraits: vec![],
                defaults: vec![],
                assoc_types: vec![],
                methods: vec![],
                span: builtin_span(),
            });
            id
        };
        self.checked.builtins.send_trait = marker("Send");
        self.checked.builtins.share_trait = marker("Share");
        let order = self.register_sync_enum(
            "Ordering",
            &["Relaxed", "Acquire", "Release", "AcqRel", "SeqCst"],
        );
        self.checked.builtins.sync_ordering_enum = order;

        let elem = Type::Param(0);
        let handle = |kind| Type::Sync(kind, Box::new(elem.clone()));
        let atomic = handle(SyncKind::Atomic);
        let order = Type::Enum(order, vec![]);
        self.register_container_intrinsic(
            "new",
            atomic.clone(),
            Some("T"),
            vec![("v", Read, elem.clone())],
            atomic.clone(),
            None,
            vec![],
            BuiltinOp::Sync(SyncOp::AtomicNew),
        );
        use AtomicOp::*;
        for (name, op, extra, ret, err) in [
            ("load", Load, vec![], elem.clone(), None),
            ("store", Store, vec![("v", elem.clone())], Type::Void, None),
            ("swap", Swap, vec![("v", elem.clone())], elem.clone(), None),
            (
                "compare_exchange",
                CompareExchange,
                vec![("expected", elem.clone()), ("desired", elem.clone())],
                elem.clone(),
                Some(elem.clone()),
            ),
            (
                "fetch_add",
                FetchAdd,
                vec![("v", elem.clone())],
                elem.clone(),
                None,
            ),
            (
                "fetch_sub",
                FetchSub,
                vec![("v", elem.clone())],
                elem.clone(),
                None,
            ),
        ] {
            let mut params = vec![("self", Read, atomic.clone())];
            params.extend(extra.into_iter().map(|(n, ty)| (n, Read, ty)));
            if op == CompareExchange {
                params.extend([
                    ("success", Read, order.clone()),
                    ("failure", Read, order.clone()),
                ]);
            } else {
                params.push(("order", Read, order.clone()));
            }
            self.register_container_intrinsic(
                name,
                atomic.clone(),
                Some("T"),
                params,
                ret,
                err,
                vec![],
                BuiltinOp::Sync(SyncOp::Atomic(op)),
            );
        }

        for (strong, weak) in [
            (SyncKind::Shared, SyncKind::Weak),
            (SyncKind::Arc, SyncKind::ArcWeak),
        ] {
            let (strong, weak) = (handle(strong), handle(weak));
            use SyncOp::*;
            for (name, owner, op, ret, err) in [
                ("new", strong.clone(), New, strong.clone(), None),
                (
                    "try_new",
                    strong.clone(),
                    TryNew,
                    strong.clone(),
                    Some(self.allocation_refusal(elem.clone())),
                ),
                ("share", strong.clone(), Share, strong.clone(), None),
                ("downgrade", strong.clone(), Downgrade, weak.clone(), None),
                (
                    "inspect",
                    strong.clone(),
                    Inspect,
                    Type::CaptureAddress,
                    None,
                ),
                ("share", weak.clone(), Share, weak.clone(), None),
                (
                    "upgrade",
                    weak,
                    Upgrade,
                    Type::Option(Box::new(strong)),
                    None,
                ),
            ] {
                let params = if matches!(op, New | TryNew) {
                    vec![("v", Take, elem.clone())]
                } else {
                    vec![("self", Read, owner.clone())]
                };
                self.register_container_intrinsic(
                    name,
                    owner,
                    Some("T"),
                    params,
                    ret,
                    err,
                    vec![],
                    BuiltinOp::Sync(op),
                );
                if op == Inspect {
                    let f = self.checked.functions.last_mut().unwrap();
                    f.accessor = Some(CheckedAccessor {
                        always: true,
                        intent: ProjectionIntent::Read,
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
    }

    pub(super) fn resolve_sync(&self, name: &str) -> Option<Declaration> {
        let b = self.checked.builtins;
        Some(match name {
            "Send" => Declaration::Trait(b.send_trait),
            "Share" => Declaration::Trait(b.share_trait),
            "Ordering" => Declaration::Enum(b.sync_ordering_enum),
            "Cancelled" => Declaration::Enum(b.cancelled_enum),
            "Atomic" => Declaration::Sync(SyncKind::Atomic),
            "Shared" => Declaration::Sync(SyncKind::Shared),
            "Weak" => Declaration::Sync(SyncKind::Weak),
            "Arc" => Declaration::Sync(SyncKind::Arc),
            "ArcWeak" => Declaration::Sync(SyncKind::ArcWeak),
            "Mutex" => Declaration::Sync(SyncKind::Mutex),
            "MutexGuard" => Declaration::Sync(SyncKind::MutexGuard),
            "Channel" => Declaration::Sync(SyncKind::Channel),
            "Sender" => Declaration::Sync(SyncKind::Sender),
            "Receiver" => Declaration::Sync(SyncKind::Receiver),
            "ChannelError" => Declaration::Enum(b.channel_error),
            "SendError" => Declaration::Enum(b.send_error),
            "RecvError" => Declaration::Enum(b.recv_error),
            _ => return None,
        })
    }

    pub(super) fn check_sync_item(
        &self,
        kind: SyncKind,
        elem: &Type,
        env: &mut TypeEnv,
        span: Span,
    ) -> Result<()> {
        if kind == SyncKind::Atomic {
            if !elem.is_atomic_item() {
                return Err(invalid(
                    span,
                    "Atomic requires bool or an integer scalar, Ptr or MutPtr",
                ));
            }
            Ok(())
        } else {
            self.require_storage(kind.name(), elem, env, span)
        }
    }

    pub(super) fn finish_atomic_arguments(
        &mut self,
        op: AtomicOp,
        elem: &Type,
        args: &mut Vec<CheckedArgument>,
        span: Span,
    ) -> Result<()> {
        use AtomicOp::*;
        if matches!(op, FetchAdd | FetchSub) && elem.integer_bounds().is_none() {
            return Err(invalid(
                span,
                "Atomic fetch_add and fetch_sub require an integer scalar",
            ));
        }
        let slots = atomic_order_slots(op);
        let order = self.checked.builtins.sync_ordering_enum;
        for &parameter in slots {
            if !args.iter().any(|a| a.parameter == parameter) {
                let id = ExprId(self.next_expr);
                self.next_expr += 1;
                args.push(CheckedArgument {
                    parameter,
                    acquisition: Acquisition::Read,
                    value: CheckedExpr {
                        id,
                        span,
                        ty: Type::Enum(order, vec![]),
                        origins: OriginSet::new(),
                        loans: vec![],
                        acquisition: None,
                        kind: CheckedExprKind::Variant(VariantId::Enum(order, 4), vec![]),
                    },
                });
            }
        }
        let constant = |slot| {
            let value = &args.iter().find(|a| a.parameter == slot).unwrap().value;
            match value.kind {
                CheckedExprKind::Variant(VariantId::Enum(id, tag), _) if id == order => {
                    Some((tag, value.span))
                }
                _ => None,
            }
        };
        let first = constant(slots[0]);
        if let Some((tag, span)) = first
            && matches!((op, tag), (Load, 2 | 3) | (Store, 1 | 3))
        {
            return Err(invalid(span, "invalid atomic ordering for this operation"));
        }
        if op == CompareExchange
            && let Some((failure, span)) = constant(slots[1])
        {
            let valid = match failure {
                0 => true,
                1 => first.is_none_or(|(success, _)| matches!(success, 1 | 3 | 4)),
                4 => first.is_none_or(|(success, _)| success == 4),
                _ => false,
            };
            if !valid {
                return Err(invalid(
                    span,
                    "invalid atomic compare_exchange failure ordering",
                ));
            }
        }
        Ok(())
    }
}

pub(super) fn atomic_method(f: &CheckedFunction) -> Option<AtomicOp> {
    match &f.body.tail.as_ref()?.kind {
        CheckedExprKind::Call(CallTarget::Builtin(BuiltinOp::Sync(SyncOp::Atomic(op))), _) => {
            Some(*op)
        }
        _ => None,
    }
}

pub(super) fn atomic_order_slots(op: AtomicOp) -> &'static [usize] {
    match op {
        AtomicOp::Load => &[1],
        AtomicOp::CompareExchange => &[3, 4],
        _ => &[2],
    }
}
