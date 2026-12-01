//! Expand derives into ordinary source AST before name, type, and borrow checking.
use crate::{
    ast::{self, *},
    source::{Diagnostic, Result, Source, Span},
};

pub(super) fn elaborate(module: &mut Module, source: &mut Source) -> Result<()> {
    let mut derived = vec![];
    let mut first = None;
    for declaration in &module.declarations {
        match declaration {
            Decl::Record {
                name,
                debug: Some(site),
                parameters,
                fields,
                ..
            } => {
                require_closed(*site, parameters)?;
                first.get_or_insert(*site);
                derived.push(debug_impl(source, *site, name, |b| record(b, name, fields)));
            }
            Decl::Enum {
                name,
                debug: Some(site),
                parameters,
                variants,
                ..
            } => {
                require_closed(*site, parameters)?;
                if let Some(named) = variants
                    .iter()
                    .find(|variant| matches!(variant.payload, VariantPayload::Named(_)))
                {
                    return Err(Diagnostic::new(
                        named.span,
                        "T010",
                        "derive Debug for named variant payloads is not implemented yet",
                    ));
                }
                first.get_or_insert(*site);
                derived.push(debug_impl(source, *site, name, |b| {
                    enum_body(b, name, variants)
                }));
            }
            _ => {}
        }
    }
    if let Some(span) = first {
        module.imports.push(Import {
            path: ImportPath::Standard(vec!["fmt".into()]),
            alias: Some(ast::DERIVE_DEBUG_MODULE.into()),
            statement_start: span.start,
            span,
        });
        module.declarations.extend(derived);
    }
    Ok(())
}

fn require_closed(site: Span, parameters: &[TypeArg]) -> Result<()> {
    if !parameters.is_empty() {
        return Err(Diagnostic::new(
            site,
            "T010",
            "derive Debug for generic types is not implemented yet",
        ));
    }
    Ok(())
}

fn debug_impl(
    source: &mut Source,
    site: Span,
    name: &str,
    build: impl FnOnce(&mut Builder<'_>) -> Block,
) -> Decl {
    let mut builder = Builder { source, site };
    let start = builder.fresh();
    let contract = builder.ty(&[ast::DERIVE_DEBUG_MODULE, "Debug"]);
    let ty = builder.ty(&[name]);
    let header = FunctionHeader {
        name: "debug".into(),
        public: false,
        parameters: vec![],
        bounds: vec![],
        params: ["self", "writer"]
            .into_iter()
            .map(|name| Param {
                name: name.into(),
                mutable: false,
                ty: None,
                default: None,
                span: builder.fresh(),
            })
            .collect(),
        result: None,
        span: start,
    };
    let body = build(&mut builder);
    let end = builder.fresh();
    Decl::Implementation {
        kind: ImplementationKind::Trait {
            contract,
            associated: vec![],
        },
        parameters: vec![],
        bounds: vec![],
        ty,
        functions: vec![Function {
            header: FunctionHeader {
                span: start.join(end),
                ..header
            },
            body,
        }],
        span: start.join(end),
    }
}

fn record(b: &mut Builder<'_>, name: &str, fields: &[Field]) -> Block {
    let start = b.fresh();
    let site = b.site;
    let mut statements = vec![];
    let tail = if fields.is_empty() {
        b.write(format!("{name} {{}}"))
    } else {
        for (index, field) in fields.iter().enumerate() {
            b.site = field.span;
            let prefix = if index == 0 {
                format!("{name} {{ {}: ", field.name)
            } else {
                format!(", {}: ", field.name)
            };
            let prefix = b.write(prefix);
            statements.push(b.propagate(prefix));
            let value = b.path(&["self", &field.name]);
            let format = b.debug(value);
            statements.push(b.propagate(format));
        }
        b.site = site;
        b.write(" }".into())
    };
    b.block(start, statements, tail)
}

fn enum_body(b: &mut Builder<'_>, name: &str, variants: &[Variant]) -> Block {
    let start = b.fresh();
    let site = b.site;
    let value = Box::new(b.path(&["self"]));
    let arms = variants
        .iter()
        .map(|variant| {
            b.site = variant.span;
            let path = ConstructorPath::Contextual(variant.name.clone());
            let pattern = b.fresh();
            let label = format!("{name}.{}", variant.name);
            let (payload, body) = match &variant.payload {
                VariantPayload::Unit => {
                    let start = b.fresh();
                    let tail = b.write(label);
                    (None, b.block(start, vec![], tail))
                }
                VariantPayload::Positional(ty) => {
                    b.site = ty.span;
                    let payload = "$debug_payload";
                    let binding = BindingPattern {
                        kind: BindingPatternKind::Name {
                            name: payload.into(),
                            mutable: false,
                        },
                        span: b.fresh(),
                    };
                    let start = b.fresh();
                    let prefix = b.write(format!("{label}("));
                    let prefix = b.propagate(prefix);
                    let value = b.path(&[payload]);
                    let render = b.debug(value);
                    let render = b.propagate(render);
                    let tail = b.write(")".into());
                    (Some(binding), b.block(start, vec![prefix, render], tail))
                }
                VariantPayload::Named(_) => unreachable!("validated enum shape"),
            };
            Arm {
                pattern: Pattern {
                    kind: PatternKind::Constructor { path, payload },
                    span: pattern,
                },
                guard: None,
                body,
            }
        })
        .collect();
    b.site = site;
    let value = b.expr(ExprKind::Match {
        value,
        arms,
        style: MatchStyle::Arms,
    });
    b.block(start, vec![], value)
}

struct Builder<'a> {
    source: &'a mut Source,
    site: Span,
}

impl Builder<'_> {
    fn fresh(&mut self) -> Span {
        self.source.generated_site(self.site)
    }

    fn expr(&mut self, kind: ExprKind) -> Expr {
        Expr {
            kind,
            span: self.fresh(),
        }
    }

    fn ty(&mut self, path: &[&str]) -> TypeExpr {
        TypeExpr {
            kind: TypeExprKind::Named {
                path: path.iter().map(|part| (*part).into()).collect(),
                args: None,
            },
            span: self.fresh(),
        }
    }

    fn path(&mut self, names: &[&str]) -> Expr {
        let (name, fields) = names.split_first().expect("nonempty generated path");
        let mut path = self.expr(ExprKind::Name((*name).into()));
        for field in fields {
            path = self.expr(ExprKind::Field(Box::new(path), (*field).into()));
        }
        path
    }

    fn call(&mut self, callee: Expr, args: Vec<Expr>) -> Expr {
        self.expr(ExprKind::Call {
            callee: Box::new(callee),
            args,
            labels: vec![],
        })
    }

    fn block(&mut self, start: Span, statements: Vec<Stmt>, tail: Expr) -> Block {
        Block {
            span: start.join(self.fresh()),
            statements,
            tail: Some(Box::new(tail)),
        }
    }

    fn debug(&mut self, value: Expr) -> Expr {
        let fmt = self.path(&[ast::DERIVE_DEBUG_MODULE, "Debug", "debug"]);
        let writer = self.path(&["writer"]);
        self.call(fmt, vec![value, writer])
    }

    fn write(&mut self, literal: String) -> Expr {
        let method = self.path(&["writer", "write_all"]);
        let bytes = self.expr(ExprKind::Bytes(literal.into_bytes()));
        self.call(method, vec![bytes])
    }

    fn propagate(&mut self, call: Expr) -> Stmt {
        let value = self.expr(ExprKind::Try(Box::new(call)));
        Stmt {
            span: value.span,
            kind: StmtKind::Expr(value),
        }
    }
}
