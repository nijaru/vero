use super::{Builder, Instance};
use crate::ir::{
    Arm, Block, Call, CheckedProgram, Expr, ExprKind, Local, Stmt, Ty, origins::Owner,
    parameters::TypeParameter,
};

pub(super) fn instance(
    program: &CheckedProgram,
    declaration: usize,
    arguments: Vec<Ty>,
    builder: &Builder,
) -> Instance {
    let template = &program.functions[declaration];
    let mut signature = program.signatures[declaration].clone();
    assert_eq!(
        signature.parameters.types.len(),
        arguments.len(),
        "checked type argument arity"
    );
    let substitution = Substitute {
        program,
        declaration,
        arguments: &arguments,
        builder,
    };
    for parameter in &mut signature.params {
        parameter.ty = substitution.ty(&parameter.ty);
    }
    signature.result = substitution.ty(&signature.result);
    for requirement in &mut signature.type_requirements {
        *requirement = requirement.map(|ty| substitution.ty(ty), |origin| origin);
    }
    let locals = template
        .locals
        .iter()
        .map(|local| Local {
            name: local.name.clone(),
            ty: substitution.ty(&local.ty),
            mutable: local.mutable,
            parameter: local.parameter,
            depth: local.depth,
        })
        .collect();
    let body = substitution.block(&template.body);
    Instance {
        declaration,
        arguments,
        signature,
        locals,
        body,
    }
}

struct Substitute<'a> {
    program: &'a CheckedProgram,
    declaration: usize,
    arguments: &'a [Ty],
    builder: &'a Builder,
}

impl Substitute<'_> {
    fn ty(&self, ty: &Ty) -> Ty {
        let concrete = ty.substitute_parameters(&|origin| origin, &|parameter: TypeParameter| {
            assert_eq!(
                parameter.owner,
                Owner::Function(self.declaration),
                "function-scoped checked type binder"
            );
            self.arguments[parameter.index].clone()
        });
        assert!(!concrete.is_open(), "closed checked instance type");
        concrete
    }

    fn block(&self, block: &Block) -> Block {
        Block {
            span: block.span,
            ty: self.ty(&block.ty),
            statements: block
                .statements
                .iter()
                .map(|statement| self.statement(statement))
                .collect(),
            tail: block.tail.as_ref().map(|tail| Box::new(self.expr(tail))),
        }
    }

    fn statement(&self, statement: &Stmt) -> Stmt {
        match statement {
            Stmt::Let { local, value } => Stmt::Let {
                local: *local,
                value: self.expr(value),
            },
            Stmt::Discard { local, value } => Stmt::Discard {
                local: *local,
                value: self.expr(value),
            },
            Stmt::Destructure { bindings, value } => Stmt::Destructure {
                bindings: bindings.clone(),
                value: self.expr(value),
            },
            Stmt::Assign { target, value } => Stmt::Assign {
                target: Box::new(self.expr(target)),
                value: self.expr(value),
            },
            Stmt::Return(value) => Stmt::Return(self.expr(value)),
            Stmt::Break { target, value } => Stmt::Break {
                target: *target,
                value: value.as_ref().map(|value| self.expr(value)),
            },
            Stmt::Continue { target } => Stmt::Continue { target: *target },
            Stmt::While {
                target,
                condition,
                body,
                continuing,
            } => Stmt::While {
                target: *target,
                condition: self.expr(condition),
                body: self.block(body),
                continuing: *continuing,
            },
            Stmt::Expr(value) => Stmt::Expr(self.expr(value)),
        }
    }

    fn expr(&self, expression: &Expr) -> Expr {
        let kind = match &expression.kind {
            ExprKind::Pipe { input, slot, stage } => ExprKind::Pipe {
                input: Box::new(super::super::PreparedOperand {
                    value: self.expr(&input.value),
                    storage: input.storage,
                }),
                slot: *slot,
                stage: Box::new(self.expr(stage)),
            },
            ExprKind::PipeInput { slot, integer } => ExprKind::PipeInput {
                slot: *slot,
                integer: *integer,
            },
            ExprKind::Sequence { prefix, terminal } => ExprKind::Sequence {
                prefix: prefix
                    .iter()
                    .map(|operand| super::super::PreparedOperand {
                        value: self.expr(&operand.value),
                        storage: operand.storage,
                    })
                    .collect(),
                terminal: Box::new(self.expr(terminal)),
            },
            ExprKind::NumericLiteral => unreachable!("numeric inference finished before instances"),
            ExprKind::Float(value) => ExprKind::Float(*value),
            ExprKind::Int(value) => ExprKind::Int(*value),
            ExprKind::Bool(value) => ExprKind::Bool(*value),
            ExprKind::Bytes(value) => ExprKind::Bytes(value.clone()),
            ExprKind::Unit => ExprKind::Unit,
            ExprKind::Local(id) => ExprKind::Local(*id),
            ExprKind::Function {
                function,
                types,
                origins,
            } => {
                let types: Vec<_> = types.iter().map(|ty| self.ty(ty)).collect();
                ExprKind::Function {
                    function: self.builder.id(*function, &types),
                    types,
                    origins: origins.clone(),
                }
            }
            ExprKind::VariantFunction(tag) => ExprKind::VariantFunction(*tag),
            ExprKind::Copy(value) => ExprKind::Copy(Box::new(self.expr(value))),
            ExprKind::Move(value) => ExprKind::Move(Box::new(self.expr(value))),
            ExprKind::Coerce(value) => ExprKind::Coerce(Box::new(self.expr(value))),
            ExprKind::Borrow(value) => ExprKind::Borrow(Box::new(self.expr(value))),
            ExprKind::Deref(value) => ExprKind::Deref(Box::new(self.expr(value))),
            ExprKind::RepeatArray(value) => ExprKind::RepeatArray(Box::new(self.expr(value))),
            ExprKind::Unary(operation, value) => {
                ExprKind::Unary(*operation, Box::new(self.expr(value)))
            }
            ExprKind::Binary(operation, left, right) => ExprKind::Binary(
                *operation,
                Box::new(self.expr(left)),
                Box::new(self.expr(right)),
            ),
            ExprKind::Field(value, field) => ExprKind::Field(Box::new(self.expr(value)), *field),
            ExprKind::Index { base, index } => ExprKind::Index {
                base: Box::new(self.expr(base)),
                index: Box::new(self.expr(index)),
            },
            ExprKind::Call {
                target,
                types,
                origins,
                args,
                delivery,
            } => {
                let mut types: Vec<_> = types.iter().map(|ty| self.ty(ty)).collect();
                let mut args = args
                    .iter()
                    .map(|operand| super::super::PreparedOperand {
                        value: self.expr(&operand.value),
                        storage: operand.storage,
                    })
                    .collect::<Vec<_>>();
                let target = match target {
                    Call::Function(id) => Call::Function(self.builder.id(*id, &types)),
                    Call::Bound(method) => {
                        let (id, applied, _) = method
                            .select(self.program, &self.arguments[method.subject])
                            .expect("selected bound dependency in native closure");
                        types = applied;
                        Call::Function(self.builder.id(id, &types))
                    }
                    Call::SharedCallable(subject)
                        if matches!(&self.arguments[*subject], Ty::FunctionPointer(_)) =>
                    {
                        assert!(delivery.is_empty(), "structural calls are positional");
                        let receiver = args.remove(0);
                        assert_eq!(receiver.storage, super::super::OperandStorage::Owned);
                        let site = receiver.value.span;
                        Call::Pointer(Box::new(Expr {
                            ty: self.arguments[*subject].clone(),
                            kind: ExprKind::Deref(Box::new(receiver.value)),
                            span: site,
                            place: None,
                            temporary: None,
                            borrowing: Default::default(),
                            case_targets: None,
                        }))
                    }
                    Call::SharedCallable(subject) => {
                        let head = super::super::traits::Head::of(&self.arguments[*subject])
                            .expect("checked callable head");
                        let target = self.program.traits.shared_callables[&head];
                        Call::Function(self.builder.id(target, &[]))
                    }
                    Call::Builtin(builtin) => Call::Builtin(*builtin),
                    Call::Pointer(callee) => Call::Pointer(Box::new(self.expr(callee))),
                };
                ExprKind::Call {
                    target,
                    types,
                    origins: origins.clone(),
                    delivery: delivery.clone(),
                    args,
                }
            }
            ExprKind::Record { fields } => ExprKind::Record {
                fields: fields
                    .iter()
                    .map(|(field, operand)| {
                        (
                            *field,
                            super::super::PreparedOperand {
                                value: self.expr(&operand.value),
                                storage: operand.storage,
                            },
                        )
                    })
                    .collect(),
            },
            ExprKind::Construct { tag, payload } => ExprKind::Construct {
                tag: *tag,
                payload: payload.as_ref().map(|value| Box::new(self.expr(value))),
            },
            ExprKind::Try { operand, plan } => ExprKind::Try {
                operand: Box::new(self.expr(operand)),
                plan: *plan,
            },
            ExprKind::If {
                condition,
                then_block,
                else_block,
            } => ExprKind::If {
                condition: Box::new(self.expr(condition)),
                then_block: self.block(then_block),
                else_block: else_block.as_ref().map(|block| self.block(block)),
            },
            ExprKind::Match {
                value,
                dereferences,
                consuming,
                retain_support,
                arms,
            } => ExprKind::Match {
                value: Box::new(self.expr(value)),
                dereferences: *dereferences,
                consuming: *consuming,
                retain_support: *retain_support,
                arms: arms
                    .iter()
                    .map(|arm| Arm {
                        retain_selected_support: arm.retain_selected_support,
                        test: arm.test,
                        tests: arm
                            .tests
                            .iter()
                            .map(|test| crate::ir::PatternTest {
                                projection: test.projection.clone(),
                                ty: self.ty(&test.ty),
                                borrow: test.borrow,
                                kind: test.kind,
                                span: test.span,
                            })
                            .collect(),
                        reachable: arm.reachable,
                        bindings: arm.bindings.clone(),
                        guard: arm.guard.as_ref().map(|guard| self.expr(guard)),
                        next_pattern: arm.next_pattern.clone(),
                        next_guard: arm.next_guard,
                        body: self.block(&arm.body),
                    })
                    .collect(),
            },
            ExprKind::Declaration {
                value,
                candidates,
                failure,
            } => ExprKind::Declaration {
                value: Box::new(self.expr(value)),
                failure: failure
                    .as_ref()
                    .map(|failure| crate::ir::DeclarationFailure {
                        reachable: failure.reachable,
                        body: self.block(&failure.body),
                    }),
                candidates: candidates
                    .iter()
                    .map(|candidate| crate::ir::DeclarationCandidate {
                        tests: candidate
                            .tests
                            .iter()
                            .map(|test| crate::ir::PatternTest {
                                projection: test.projection.clone(),
                                ty: self.ty(&test.ty),
                                borrow: test.borrow,
                                kind: test.kind,
                                span: test.span,
                            })
                            .collect(),
                        reachable: candidate.reachable,
                        bindings: candidate.bindings.clone(),
                        continuation: self.block(&candidate.continuation),
                    })
                    .collect(),
            },
            ExprKind::Loop { target, body } => ExprKind::Loop {
                target: *target,
                body: self.block(body),
            },
            ExprKind::Block(block) => ExprKind::Block(self.block(block)),
        };
        // Source facts refer to the authoritative template's loans/capabilities.
        // They are carried unchanged, never reinterpreted using concrete Copy
        // knowledge. Native lowering consumes types and frozen operations only.
        Expr {
            ty: self.ty(&expression.ty),
            kind,
            span: expression.span,
            place: expression.place.clone(),
            temporary: expression.temporary,
            borrowing: expression.borrowing.clone(),
            case_targets: expression.case_targets.clone(),
        }
    }
}
