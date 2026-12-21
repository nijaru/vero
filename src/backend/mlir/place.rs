use super::*;

impl<'p> Function<'_, 'p> {
    pub(super) fn address(&mut self, expr: &'p CheckedExpr) -> Option<Value> {
        match &expr.kind {
            Expr::Place(place) if expr.acquisition != Some(Acquisition::Move) => self.place(place),
            Expr::Project(base, projection) if expr.acquisition != Some(Acquisition::Move) => {
                let ptr = self.address(base)?;
                Some(self.project_ptr(ptr, &base.ty, projection, expr.span)?.0)
            }
            _ => {
                let value = self.expr(expr)?;
                let ptr = self.spill(&value);
                self.own_temporary(&ptr, &expr.ty);
                Some(ptr)
            }
        }
    }

    pub(super) fn move_projected_temporary(&mut self, expr: &'p CheckedExpr) -> Option<Value> {
        let mut root = expr;
        let mut projections = Vec::new();
        let mut needs_drop = self.module.drop_id(&expr.ty).is_some();
        while let Expr::Project(base, part) = &root.kind {
            needs_drop |= self.module.drop_id(&base.ty).is_some();
            projections.push(part);
            root = base;
        }
        if needs_drop {
            if drop::owns_value(root)
                && let Some(path) = self
                    .module
                    .static_drop_path(&root.ty, projections.into_iter().rev())
            {
                let value = self.expr(root)?;
                return Some(self.split_temporary(value, &root.ty, &path));
            }
            self.partial_drop_limit(expr.span);
        }
        let Expr::Project(base, projection) = &expr.kind else {
            unreachable!()
        };
        let ptr = self.address(base)?;
        let ptr = self.project_ptr(ptr, &base.ty, projection, expr.span)?.0;
        Some(self.load(&ptr, &self.ty(&expr.ty)))
    }

    // The enclosing expression takes the selected value. Register disjoint
    // siblings in field order so full-expression cleanup drops them in reverse
    // order, even if evaluating a later operand propagates a typed exit.
    fn split_temporary(&mut self, value: Value, ty: &Type, path: &[usize]) -> Value {
        let Some((&taken, rest)) = path.split_first() else {
            return value;
        };
        let mut selected = None;
        for index in 0..self.module.splittable_fields(ty).unwrap() {
            let field = layout::field(self.module.program, ty, index);
            if index == taken {
                let child = self.extract(&value, index, &self.ty(field));
                selected = Some(self.split_temporary(child, field, rest));
            } else if self.module.drop_id(field).is_some() {
                let child = self.extract(&value, index, &self.ty(field));
                self.prepare_owner(&child, field);
            }
        }
        selected.unwrap()
    }

    pub(super) fn place(&mut self, place: &'p CheckedPlace) -> Option<Value> {
        let mut ptr = self.frame.locals[place.root.0].clone();
        if self.frame.local_types[place.root.0].borrowed
            || self.frame.indirect_slots.contains(&place.root)
        {
            ptr = self.load(&ptr, "!llvm.ptr");
        }
        let mut ty = &self.frame.local_types[place.root.0].ty;
        for projection in &place.projections {
            (ptr, ty) = self.project_ptr(ptr, ty, projection, place.span)?;
        }
        Some(ptr)
    }

    fn project_ptr(
        &mut self,
        ptr: Value,
        ty: &'p Type,
        projection: &'p Projection,
        span: Span,
    ) -> Option<(Value, &'p Type)> {
        let (ptr, ty) = match ty {
            Type::ArenaVal(elem) | Type::Pool(PoolKind::PoolView, elem)
                if matches!(projection, Projection::Field(_)) =>
            {
                (self.load(&ptr, "!llvm.ptr"), elem.as_ref())
            }
            _ => (ptr, ty),
        };
        match projection {
            Projection::BoxPayload => self.box_payload_ptr(&ptr, ty),
            Projection::Field(index) => {
                let ptr = self.gep(&ptr, &self.ty(ty), &format!("0, {index}"), "");
                Some((ptr, layout::field(self.module.program, ty, *index)))
            }
            Projection::Column(index, column_ty) => {
                let view = self.table_column(&ptr, ty, *index);
                Some((self.spill(&view), column_ty))
            }
            Projection::Index(index) => {
                let proved = self.module.program.proven_indexes.contains(&index.id);
                let index = self.expr(index)?;
                let (ptr, len, elem) = match ty {
                    Type::Array { elem, len } => {
                        (ptr, self.int("i64", len.array_length()), elem.as_ref())
                    }
                    Type::List(elem) => {
                        let list = self.load(&ptr, layout::LIST);
                        let (ptr, len) = self.view_parts(&list);
                        (ptr, len, elem.as_ref())
                    }
                    Type::Span(elem) | Type::MutSpan(elem) => {
                        let view = self.load(&ptr, VIEW);
                        let (ptr, len) = self.view_parts(&view);
                        (ptr, len, elem.as_ref())
                    }
                    _ => unreachable!("checked index projection"),
                };
                if !proved {
                    let valid = self.icmp("ult", &index, &len);
                    self.require(&valid, span, "index out of bounds");
                }
                // Either the checked proof or the dominating guard establishes
                // a live element. Raw pointer arithmetic uses the plain GEP.
                let address = self.value(
                    "!llvm.ptr",
                    format_args!(
                        "llvm.getelementptr inbounds {}[{}] : (!llvm.ptr, i64) -> !llvm.ptr, {}",
                        ptr.name,
                        index.name,
                        self.ty(elem)
                    ),
                );
                Some((address, elem))
            }
        }
    }

    pub(super) fn array_view(&mut self, expr: &'p CheckedExpr, len: u64) -> Option<Value> {
        let ptr = self.address(expr)?;
        let len = self.int("i64", len);
        Some(self.view(&ptr, &len))
    }

    pub(super) fn yield_address(&mut self, address: &Value) {
        let resume = self.label();
        let suspension = self.frame.suspension.as_mut().unwrap();
        let (body, binding_ptr, selector) = (
            suspension.body,
            suspension.binding_ptr.clone(),
            suspension.site_selector.clone(),
        );
        let site = suspension.sites.len();
        suspension.sites.push(resume);
        let site = self.int("i64", site);
        self.store(&selector, &site);
        self.store(&binding_ptr, address);
        self.jump(body);
        // Ordinary caller exits reach this continuation; traps have no edge.
        self.incoming.insert(resume);
        self.begin(resume);
    }

    pub(super) fn with_projection(
        &mut self,
        accessor: FnId,
        args: &'p [CheckedArgument],
        binding: crate::checked::LocalId,
        body: &'p CheckedBlock,
        otherwise: Option<&'p CheckedExpr>,
    ) -> Option<Value> {
        let function = &self.module.program.functions[accessor.0];
        // Always pass the receiver's address, even when the ordinary ABI
        // would pass this read parameter by value.
        let Expr::Place(receiver) = &args[0].value.kind else {
            unreachable!("checked accessor receiver must be a direct place");
        };
        // An index expression can prepare owners too. Keep those in the
        // activation's argument range until the accessor has resumed.
        let arg_depth = self.frame.temporaries.len();
        let receiver = self.place(receiver)?;
        let (arguments, owners) = self.prepare_arguments(&function.params, &args[1..])?;
        for owner in owners {
            self.relinquish(owner);
        }
        let arg_temporaries = arg_depth..self.frame.temporaries.len();
        let select = self.slot("i64");
        let site_selector = self.slot("i64");
        let miss_tag = self.int("i64", 0);
        self.store(&select, &miss_tag);
        let caller_body = self.label();
        let resume = self.label();
        let finished = self.label();
        let binding_ptr = self.frame.locals[binding.0].clone();

        // Separate lexical slots and defer tables, in one native stack frame.
        // The same storage is live from acquisition through resumption.
        let caller = std::mem::take(&mut self.frame);
        // Save pointers as well as by-value arguments in dominating slots:
        // an enclosing accessor's dispatcher may re-enter this activation.
        self.frame.indirect_slots = function
            .params
            .iter()
            .enumerate()
            .filter(|(i, param)| *i == 0 || indirect(param))
            .map(|(_, param)| param.local)
            .collect();
        self.allocate_locals(
            DropBody::Function(accessor),
            &function.locals,
            &function.params,
            &[],
        );
        for (param, argument) in function
            .params
            .iter()
            .zip(std::iter::once(receiver).chain(arguments))
        {
            self.store(&self.frame.locals[param.local.0].clone(), &argument);
            self.set_local_live(param.local, true);
        }
        self.frame.suspension = Some(Suspension {
            result: function.call_type(),
            binding_ptr,
            body: caller_body,
            site_selector,
            sites: Vec::new(),
            finished,
        });
        self.block(&function.body);
        let suspension = self.frame.suspension.take().unwrap();
        self.frame = caller;

        let mut normal_hit = false;
        let mut early = Vec::new();
        if self.begin(caller_body) {
            self.frame.projections.push(ProjectionContinuation {
                binding,
                selector: select.clone(),
                resume,
                arg_temporaries: arg_temporaries.clone(),
                early: Vec::new(),
            });
            if self.block(body).is_some() {
                let normal_tag = self.int("i64", 1);
                self.store(&select, &normal_tag);
                self.jump(resume);
                normal_hit = true;
            }
            early = self.frame.projections.pop().unwrap().early;
        }
        if self.begin(resume) {
            let (last, sites) = suspension.sites.split_last().unwrap();
            let site = self.load(&suspension.site_selector, "i64");
            for (i, &destination) in sites.iter().enumerate() {
                let next = self.label();
                let expected = self.int("i64", i);
                let matches = self.icmp("eq", &site, &expected);
                self.conditional(&matches, destination, next);
                self.begin(next);
            }
            self.jump(*last);
        }

        // Arrival here means the activation has already finished cleaning up.
        // An unyielded activation uses tag 0, fallthrough uses 1, and all
        // transfers use distinct tags routed to their own static continuation.
        let outcome = self.joined(finished, &self.ty(&suspension.result))?;
        let tag = self.load(&select, "i64");
        for (i, destination) in early.into_iter().enumerate() {
            let next = self.label();
            let expected = self.int("i64", i + 2);
            let matches = self.icmp("eq", &tag, &expected);
            self.conditional(&matches, destination, next);
            self.begin(next);
        }
        // Acquisition failure and ordinary completion carry the accessor's
        // Result. A pending caller transfer has already left above.
        if function.result_header_err.is_some() {
            self.drop_temporary_range(arg_temporaries);
            return Some(outcome);
        }
        // A guaranteed projection has no miss continuation. If its body
        // diverges, only the transfers dispatched above can finish it.
        if function.accessor.as_ref().unwrap().always {
            if !normal_hit {
                self.trap(body.span, "required accessor fell through without yielding");
                return None;
            }
            let hit = self.icmp("ne", &tag, &miss_tag);
            self.require(&hit, body.span, "required accessor did not yield");
            self.drop_temporary_range(arg_temporaries);
            return Some(self.unit());
        }
        self.drop_temporary_range(arg_temporaries);
        if normal_hit {
            let hit = self.label();
            let miss = self.label();
            let zero = self.int("i64", 0);
            let did_miss = self.icmp("eq", &tag, &zero);
            self.conditional(&did_miss, miss, hit);
            self.begin(miss);
            if otherwise.is_none_or(|expr| self.full_expression(|this| this.expr(expr)).is_some()) {
                self.jump(hit);
            }
            self.begin(hit);
            Some(self.unit())
        } else {
            if let Some(otherwise) = otherwise {
                self.full_expression(|this| this.expr(otherwise))?;
            }
            Some(self.unit())
        }
    }
}
