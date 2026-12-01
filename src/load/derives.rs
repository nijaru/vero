//! Expand derives into ordinary source AST before name, type, and borrow checking.
use crate::{
    ast::{self, *},
    source::{Diagnostic, Result, Source, Span},
};

pub(super) fn elaborate(module: &mut Module, source: &mut Source) -> Result<()> {
    let mut derived = vec![];
    let mut first = None;
    for declaration in &module.declarations {
        let Decl::Record {
            name,
            debug: Some(site),
            parameters,
            fields,
            ..
        } = declaration
        else {
            continue;
        };
        if !parameters.is_empty() {
            return Err(Diagnostic::new(
                *site,
                "T010",
                "derive Debug for generic records is not implemented yet",
            ));
        }
        first.get_or_insert(*site);
        derived.push(debug_impl(source, *site, name, fields));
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

fn debug_impl(source: &mut Source, site: Span, name: &str, fields: &[Field]) -> Decl {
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
    let block = builder.fresh();
    let mut statements = vec![];
    let tail = if fields.is_empty() {
        builder.write(format!("{name} {{}}"))
    } else {
        for (index, field) in fields.iter().enumerate() {
            builder.site = field.span;
            let prefix = if index == 0 {
                format!("{name} {{ {}: ", field.name)
            } else {
                format!(", {}: ", field.name)
            };
            let prefix = builder.write(prefix);
            statements.push(builder.propagate(prefix));
            let fmt = builder.path(&[ast::DERIVE_DEBUG_MODULE, "Debug", "debug"]);
            let value = builder.path(&["self", &field.name]);
            let writer = builder.path(&["writer"]);
            let format = builder.call(fmt, vec![value, writer]);
            statements.push(builder.propagate(format));
        }
        builder.site = site;
        builder.write(" }".into())
    };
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
            body: Block {
                statements,
                tail: Some(Box::new(tail)),
                span: block.join(end),
            },
        }],
        span: start.join(end),
    }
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
