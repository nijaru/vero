use super::*;

pub(super) struct Indexed {
    pub(super) view: PlaceId,
    cursor: PlaceId,
    len: ValueId,
    /// Partition stride and the lane-private element to publish on the latch.
    partition: Option<(ValueId, PlaceId)>,
}

impl<E: MirTypeEnv, P: Phase> Builder<'_, '_, E, P> {
    pub(super) fn begin_indexed(
        &mut self,
        src: &CheckedExpr,
        pattern: &CheckedPattern,
        length: Option<Type>,
    ) -> Option<Indexed> {
        let span = src.span;
        let int = self.env.int_ty();
        let (view, start, len, partition, name) = if let Some(length) = length {
            let view = self.materialize(src)?;
            if !P::IS_SPECIALIZED
                && matches!(src.kind, Expr::Place(_))
                && src.acquisition != Some(Acquisition::Move)
            {
                self.snapshot(view, src, src.acquisition.unwrap_or(Acquisition::Read));
            }
            let zero = self.emit_const(MirConstantValue::Int(0), int.clone(), span);
            let len = self.emit_const(Self::const_operand(length, &Type::Int), int.clone(), span);
            (view, zero, len, None, "__index_cursor")
        } else {
            let value = self.lower_expr(src)?;
            let view = self.spill_temp(value, span);
            let start = self.emit_val(
                InstKind::Device(DeviceInst::GlobalLaneId),
                MirTy::Value(int.clone()),
                span,
            );
            let step = self.emit_val(
                InstKind::Device(DeviceInst::TotalLanes),
                MirTy::Value(int.clone()),
                span,
            );
            let call = self.body.semantics.calls.push(CallPlan {
                target: MirCallTarget::Builtin(MirBuiltinOp::Checked(BuiltinOp::Gpu(GpuOp::Len))),
                args: Box::new([CallArg {
                    parameter: 0,
                    value,
                    acquisition: Acquisition::Read,
                    is_pack_spread: false,
                }]),
                return_ty: int.clone(),
            });
            let len = self.emit_val(InstKind::Call(call), MirTy::Value(int), span);
            let Pattern::Bind(id) = pattern.kind else {
                unreachable!("checked partition binding")
            };
            let root = self.local_map[&id];
            self.body.locals[root].borrowed = false;
            let element = self.body.places.push(Place {
                root,
                ty: self.body.locals[root].ty.clone(),
                projections: Box::new([]),
            });
            (view, start, len, Some((step, element)), "__part_cursor")
        };
        let cursor = self.spill_temp(start, span);
        self.body.locals[self.body.places[cursor].root].name = name.into();
        Some(Indexed {
            view,
            cursor,
            len,
            partition,
        })
    }

    pub(super) fn indexed_header(
        &mut self,
        state: &Indexed,
        pattern: &CheckedPattern,
        body: BlockId,
        merge: BlockId,
        span: Span,
    ) {
        let index = self.copy_place(state.cursor, span);
        let condition = self.emit_val(
            InstKind::Binary(BinaryOp::Lt, index, state.len),
            MirTy::Value(self.env.bool_ty()),
            span,
        );
        let bind = self.new_block();
        self.terminate(Terminator::Branch {
            condition,
            yes: Edge::goto(bind),
            no: Edge::goto(merge),
        });
        self.switch_to(bind);
        let ty = self.resolve_ty(&pattern.ty);
        let value = self.emit_val(
            InstKind::LoadIndex {
                base: state.view,
                index,
                proven_in_bounds: true,
            },
            MirTy::Value(ty),
            span,
        );
        let source = if self.borrows(pattern) {
            self.project_pattern(
                Some(state.view),
                PlaceProjection::Index {
                    index,
                    proven_in_bounds: true,
                },
                pattern,
            )
        } else {
            None
        };
        self.lower_pattern_branch(pattern, (value, source), body, merge, span);
    }

    pub(super) fn advance_indexed(&mut self, state: Indexed, span: Span) {
        let index = self.copy_place(state.cursor, span);
        let int = MirTy::Value(self.env.int_ty());
        let next = if let Some((step, element)) = state.partition {
            // GPU proof excludes early returns and breaks from a partition.
            let base = self.emit_val(
                InstKind::AddressOf(state.view),
                MirTy::PlaceRef(self.body.places[state.view].ty.clone()),
                span,
            );
            let value = self.copy_place(element, span);
            self.emit_void(
                InstKind::StoreIndex {
                    base,
                    index,
                    value,
                    proven_in_bounds: true,
                },
                span,
            );
            // Never form index + step if it would reach or cross the end.
            let rem = self.emit_val(
                InstKind::Binary(BinaryOp::Sub, state.len, index),
                int.clone(),
                span,
            );
            let condition = self.emit_val(
                InstKind::Binary(BinaryOp::Lt, step, rem),
                MirTy::Value(self.env.bool_ty()),
                span,
            );
            let add = self.new_block();
            let join = self.new_block();
            let next = self.add_block_param(join, int.clone(), span);
            self.mark_selection(join);
            self.terminate(Terminator::Branch {
                condition,
                yes: Edge::goto(add),
                no: Edge::with_args(join, [state.len]),
            });
            self.switch_to(add);
            let sum = self.emit_val(InstKind::Binary(BinaryOp::Add, index, step), int, span);
            self.terminate(Terminator::Goto(Edge::with_args(join, [sum])));
            self.switch_to(join);
            next
        } else {
            let one = self.emit_const(MirConstantValue::Int(1), self.env.int_ty(), span);
            self.emit_val(InstKind::Binary(BinaryOp::Add, index, one), int, span)
        };
        let store = self.body.semantics.stores.push(StorePlan {
            target: StoreTarget::Place(state.cursor),
            value: next,
            op: None,
            partial_init: false,
        });
        self.emit_void(InstKind::Store(store), span);
    }
}
