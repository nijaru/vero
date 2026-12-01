//! Expand derives into ordinary source AST before name, type, and borrow checking.
use crate::{
    ast::{self, *},
    source::{Source, Span},
};

pub(super) fn elaborate(module: &mut Module, source: &mut Source) {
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
                first.get_or_insert(*site);
                derived.push(debug_impl(source, *site, name, parameters, |b| {
                    record(b, name, fields)
                }));
            }
            Decl::Enum {
                name,
                debug: Some(site),
                parameters,
                variants,
                ..
            } => {
                first.get_or_insert(*site);
                derived.push(debug_impl(source, *site, name, parameters, |b| {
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
}

fn debug_impl(
    source: &mut Source,
    site: Span,
    name: &str,
    parameters: &[TypeArg],
    build: impl FnOnce(&mut Builder<'_>) -> Block,
) -> Decl {
    let mut builder = Builder { source, site };
    let start = builder.fresh();
    let contract = builder.ty(&[ast::DERIVE_DEBUG_MODULE, "Debug"]);
    let arguments = (!parameters.is_empty()).then(|| builder.parameters(parameters));
    let ty = TypeExpr {
        kind: TypeExprKind::Named {
            path: vec![name.into()],
            args: arguments,
        },
        span: builder.fresh(),
    };
    let binders = builder.parameters(parameters);
    // The signature, including Write and W.Error, is inherited by position.
    // Never collide with an author's type binder that happens to be named W.
    let writer = builder.ty(&["$debug_writer"]);
    let header = FunctionHeader {
        name: "debug".into(),
        public: false,
        parameters: vec![TypeArg::Type(writer)],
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
        parameters: binders,
        // This implements Debug throughout the nominal type's domain. The
        // checker resolves every field's Debug call; no extra bounds are
        // inferred from a field's spelling or from concrete applications.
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
    named_fields(b, name, fields, |b, _, field| {
        b.path(&["self", &field.name])
    })
}

fn named_fields(
    b: &mut Builder<'_>,
    name: &str,
    fields: &[Field],
    value: impl Fn(&mut Builder<'_>, usize, &Field) -> Expr,
) -> Block {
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
            let value = value(b, index, field);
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
            let span = b.fresh();
            let path = ConstructorPath::Contextual(variant.name.clone());
            let label = format!("{name}.{}", variant.name);
            let (kind, body) = match &variant.payload {
                VariantPayload::Unit => {
                    let start = b.fresh();
                    let tail = b.write(label);
                    (
                        PatternKind::Constructor {
                            path,
                            payload: None,
                        },
                        b.block(start, vec![], tail),
                    )
                }
                VariantPayload::Positional(ty) => {
                    b.site = ty.span;
                    let payload = "$debug_payload";
                    let binding = b.binding(payload.into());
                    let start = b.fresh();
                    let prefix = b.write(format!("{label}("));
                    let prefix = b.propagate(prefix);
                    let value = b.path(&[payload]);
                    let render = b.debug(value);
                    let render = b.propagate(render);
                    let tail = b.write(")".into());
                    (
                        PatternKind::Constructor {
                            path,
                            payload: Some(binding),
                        },
                        b.block(start, vec![prefix, render], tail),
                    )
                }
                VariantPayload::Named(fields) => {
                    let path = Box::new(b.expr(ExprKind::ContextualCase(variant.name.clone())));
                    let names: Vec<_> = (0..fields.len())
                        .map(|index| format!("$debug_payload{index}"))
                        .collect();
                    let pattern_fields = fields
                        .iter()
                        .zip(&names)
                        .map(|(field, name)| {
                            b.site = field.span;
                            let span = b.fresh();
                            RecordPatternField::Field {
                                name: field.name.clone(),
                                pattern: b.binding(name.clone()),
                                span,
                            }
                        })
                        .collect();
                    b.site = variant.span;
                    let body =
                        named_fields(b, &label, fields, |b, index, _| b.path(&[&names[index]]));
                    (
                        PatternKind::Record(RecordPattern {
                            path,
                            fields: pattern_fields,
                        }),
                        body,
                    )
                }
            };
            Arm {
                pattern: Pattern { kind, span },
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

    fn parameters(&mut self, parameters: &[TypeArg]) -> Vec<TypeArg> {
        parameters
            .iter()
            .cloned()
            .map(|mut arg| {
                let span = self.source.generated_site(arg.span());
                match &mut arg {
                    TypeArg::Type(ty) => ty.span = span,
                    TypeArg::Origin(origin) => origin.span = span,
                    TypeArg::ConstInteger(integer) => integer.span = span,
                }
                arg
            })
            .collect()
    }

    fn binding(&mut self, name: String) -> BindingPattern {
        BindingPattern {
            kind: BindingPatternKind::Name {
                name,
                mutable: false,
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
