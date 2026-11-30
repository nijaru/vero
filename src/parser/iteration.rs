//! Elaborate a statement into an owned cursor scope and an ordinary match loop.
use crate::{ast::*, source::Span};

const CURSOR: &str = "$cursor";

pub(super) fn elaborate(
    start: Span,
    keyword: Span,
    connector: Span,
    label: Option<OriginExpr>,
    pattern: BindingPattern,
    iterable: Expr,
    body: Block,
) -> Stmt {
    // The checker keys facts by span. Give generated nodes distinct sites in
    // and starting inside the two reserved words, never in the written body.
    let site = |span: Span, from: usize, to: usize| Span {
        start: span.start + from,
        end: span.start + to,
        ..span
    };
    let end = body.span;
    let span = start.join(end);
    let iterable_end = iterable.span;
    let user_pattern = Arm {
        pattern: variant("Some", Some(pattern), site(keyword, 0, 0)),
        guard: None,
        body,
    };
    let exit = Arm {
        pattern: variant("None", None, site(keyword, 1, 1)),
        guard: None,
        body: Block {
            span: site(keyword, 2, 2),
            statements: vec![Stmt {
                span: site(keyword, 3, 3),
                kind: StmtKind::Break {
                    label: None,
                    value: None,
                },
            }],
            tail: None,
        },
    };
    let cursor = Expr {
        kind: ExprKind::Name(CURSOR.into()),
        span: site(connector, 2, 2),
    };
    let receiver = Expr {
        kind: ExprKind::Borrow {
            exclusive: true,
            place: Box::new(cursor),
        },
        span: site(connector, 1, 1),
    };
    let next = protocol_call(
        "Iterator",
        "next",
        receiver,
        site(connector, 1, 2),
        [site(connector, 0, 0), site(connector, 0, 1), connector],
    );
    let selection = Expr {
        span: connector.join(end),
        kind: ExprKind::Match {
            value: Box::new(next),
            arms: vec![user_pattern, exit],
            style: MatchStyle::For,
        },
    };
    let loop_span = site(keyword, 2, 3).join(end);
    let advance = Expr {
        span: loop_span,
        kind: ExprKind::Loop {
            label,
            statement: Some(LoopStatement::For),
            body: Block {
                span: site(keyword, 3, 3).join(end),
                statements: vec![],
                tail: Some(Box::new(selection)),
            },
        },
    };
    let init = protocol_call(
        "IntoIterator",
        "into_iter",
        iterable,
        keyword.join(iterable_end),
        [site(keyword, 0, 1), site(keyword, 0, 2), keyword],
    );
    Stmt {
        span,
        kind: StmtKind::Expr(Expr {
            span,
            kind: ExprKind::For(Block {
                span: site(keyword, 1, 2).join(end),
                statements: vec![
                    Stmt {
                        span: site(keyword, 1, 2).join(iterable_end),
                        kind: StmtKind::Let {
                            name: CURSOR.into(),
                            mutable: true,
                            annotation: None,
                            value: init,
                        },
                    },
                    Stmt {
                        span: loop_span,
                        kind: StmtKind::Expr(advance),
                    },
                ],
                tail: None,
            }),
        }),
    }
}

fn protocol_call(
    trait_name: &str,
    method: &str,
    receiver: Expr,
    span: Span,
    path_sites: [Span; 3],
) -> Expr {
    let [module, namespace, member] = path_sites;
    let root = Expr {
        span: module,
        kind: ExprKind::Name(ITERATION_MODULE.into()),
    };
    let path = Expr {
        span: namespace,
        kind: ExprKind::Field(Box::new(root), trait_name.into()),
    };
    let callee = Expr {
        span: member,
        kind: ExprKind::Field(Box::new(path), method.into()),
    };
    Expr {
        span,
        kind: ExprKind::Call {
            callee: Box::new(callee),
            args: vec![receiver],
            labels: vec![],
        },
    }
}

fn variant(name: &str, payload: Option<BindingPattern>, span: Span) -> Pattern {
    Pattern {
        kind: PatternKind::Constructor {
            path: ConstructorPath::Contextual(name.into()),
            payload,
        },
        span,
    }
}

// The formatter visits only the parts the author wrote. The expansion is the
// source of truth for checking; this view adds no instructions or syntax nodes.
pub(crate) fn source(scope: &Block) -> (&BindingPattern, usize, &Expr, &Block) {
    let [init, advance] = scope.statements.as_slice() else {
        unreachable!("for scope")
    };
    let StmtKind::Let {
        value: Expr {
            kind: ExprKind::Call { args, .. },
            ..
        },
        ..
    } = &init.kind
    else {
        unreachable!("for cursor initialization")
    };
    let StmtKind::Expr(Expr {
        kind: ExprKind::Loop { body, .. },
        ..
    }) = &advance.kind
    else {
        unreachable!("for loop")
    };
    let Some(Expr {
        kind: ExprKind::Match { arms, .. },
        span: selection,
    }) = body.tail.as_deref()
    else {
        unreachable!("for loop step")
    };
    let PatternKind::Constructor {
        payload: Some(pattern),
        ..
    } = &arms[0].pattern.kind
    else {
        unreachable!("for binding")
    };
    (pattern, selection.start, &args[0], &arms[0].body)
}
