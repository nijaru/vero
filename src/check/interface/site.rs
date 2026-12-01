//! Site inspection projects the universal checked body, before specialization.
use crate::{
    ir::{
        Block, Call, CheckedProgram, Expr, ExprKind, OperandStorage, PreparedOperand, Stmt,
        loans::Access, traits::Head,
    },
    source::{Source, Span},
};
use serde::Serialize;
use std::fmt::Write;

#[derive(Serialize)]
struct View<'a> {
    start: (usize, usize),
    end: (usize, usize),
    ty: String,
    acquisition: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    target: Option<Target<'a>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    operands: Vec<Operand>,
}

#[derive(Serialize)]
struct Target<'a> {
    kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<&'a str>,
    #[serde(rename = "trait", skip_serializing_if = "Option::is_none")]
    contract: Option<&'a str>,
}

#[derive(Serialize)]
struct Operand {
    // Rows stay in evaluation order. A labelled call can deliver them in a
    // different order, and a cancelled prefix has no delivery at all.
    #[serde(skip_serializing_if = "Option::is_none")]
    parameter: Option<usize>,
    ty: String,
    preparation: &'static str,
}

pub(super) fn inspect(
    program: &CheckedProgram,
    source: &Source,
    file: usize,
    line: usize,
    column: usize,
    json: bool,
) -> Result<String, String> {
    let offset = source.byte_offset(line, column).ok_or_else(|| {
        format!(
            "no source position at {}:{line}:{column}",
            source.path.display()
        )
    })?;
    let mut site = Site {
        file,
        offset,
        written_end: source.text().len(),
        best: None,
    };
    for function in &program.functions {
        site.block(&function.body);
    }
    let expr = site.best.ok_or_else(|| {
        format!(
            "no checked expression at {}:{line}:{column}",
            source.path.display()
        )
    })?;
    let evaluated = acquisition_expr(expr);
    let mut view = View {
        start: source.byte_position(expr.span.start),
        end: source.byte_position(expr.span.end),
        ty: program.type_name(&expr.ty),
        acquisition: acquisition(evaluated),
        target: None,
        operands: vec![],
    };
    match &evaluated.kind {
        ExprKind::Call {
            target,
            args,
            delivery,
            ..
        } => {
            view.target = Some(call_target(program, target));
            if delivery.is_empty() {
                view.operands = args
                    .iter()
                    .enumerate()
                    .map(|(index, arg)| operand(program, arg, Some(index + 1)))
                    .collect();
            } else {
                let mut order = vec![None; args.len()];
                for (parameter, &index) in delivery.iter().enumerate() {
                    order[index] = Some(parameter + 1);
                }
                view.operands = args
                    .iter()
                    .zip(order)
                    .map(|(arg, parameter)| operand(program, arg, parameter))
                    .collect();
            }
        }
        ExprKind::Sequence { prefix, .. } => {
            view.operands = prefix
                .iter()
                .map(|arg| operand(program, arg, None))
                .collect();
        }
        _ => {}
    }
    view.render(json)
}

fn acquisition_expr(mut expr: &Expr) -> &Expr {
    while let ExprKind::Coerce(inner) = &expr.kind {
        expr = inner;
    }
    expr
}

fn acquisition(expr: &Expr) -> &'static str {
    match &expr.kind {
        ExprKind::Copy(_) => "copy",
        ExprKind::Move(_) => "move",
        ExprKind::Borrow(_)
            if expr
                .ty
                .borrow()
                .is_some_and(|(_, access)| access == Access::Exclusive) =>
        {
            "borrow_exclusive"
        }
        ExprKind::Borrow(_) => "borrow_shared",
        ExprKind::Sequence { .. } => "cancelled",
        _ if !expr.is_value() => "place",
        _ => "value",
    }
}

fn operand(program: &CheckedProgram, arg: &PreparedOperand, parameter: Option<usize>) -> Operand {
    let preparation = match arg.storage {
        OperandStorage::Owned => acquisition(acquisition_expr(&arg.value)),
        OperandStorage::ReservedReference { adjusted: true } => "reserved_implicit_exclusive",
        OperandStorage::ReservedReference { adjusted: false } => "reserved_exclusive",
    };
    Operand {
        parameter,
        ty: program.type_name(&arg.value.ty),
        preparation,
    }
}

fn call_target<'a>(program: &'a CheckedProgram, target: &Call) -> Target<'a> {
    let mut result = Target {
        kind: "function",
        name: None,
        contract: None,
    };
    match target {
        Call::Function(id) => {
            let signature = &program.signatures[*id];
            result.name = Some(&signature.name)
                .filter(|name| !name.starts_with('$'))
                .map(String::as_str);
            if let Some(implementation) = signature.implementation {
                let header = &program.implementations[implementation];
                result.kind = "method";
                result.contract = Head::of(&header.ty)
                    .and_then(|head| program.traits.by_head.get(&head))
                    .and_then(|witnesses| {
                        witnesses
                            .iter()
                            .find(|(_, witness)| witness.implementation == implementation)
                    })
                    .map(|(&trait_id, _)| program.traits.names[trait_id].as_str());
            }
        }
        Call::Bound(method) => {
            result.kind = "bound_method";
            result.name = Some(&program.trait_signatures[method.requirement].name);
            result.contract = Some(&program.traits.names[method.trait_id]);
        }
        Call::Callable(_) => result.kind = "callable",
        Call::Pointer(_) => result.kind = "function_pointer",
        Call::Builtin(_) => result.kind = "builtin",
        Call::PreparedPointer => unreachable!("checked source precedes instances"),
    }
    result
}

impl View<'_> {
    fn render(self, json: bool) -> Result<String, String> {
        if json {
            return serde_json::to_string_pretty(&self)
                .map(|text| text + "\n")
                .map_err(|error| format!("cannot render checked expression: {error}"));
        }
        let (line, column) = self.start;
        let (last_line, last_column) = self.end;
        let mut text = format!(
            "{line}:{column}-{last_line}:{last_column}: {} ({})\n",
            self.ty, self.acquisition
        );
        if let Some(target) = self.target {
            write!(text, "  call: {}", target.kind).unwrap();
            if let Some(name) = target.name {
                if let Some(contract) = target.contract {
                    write!(text, " {contract}.{name}").unwrap();
                } else {
                    write!(text, " {name}").unwrap();
                }
            }
            text.push('\n');
        }
        for (index, arg) in self.operands.iter().enumerate() {
            write!(
                text,
                "  prepare {}: {} {}",
                index + 1,
                arg.preparation,
                arg.ty
            )
            .unwrap();
            if let Some(parameter) = arg.parameter {
                write!(text, " -> parameter {parameter}").unwrap();
            }
            text.push('\n');
        }
        Ok(text)
    }
}

struct Site<'a> {
    file: usize,
    offset: usize,
    written_end: usize,
    best: Option<&'a Expr>,
}

impl<'a> Site<'a> {
    fn contains(&self, span: Span) -> bool {
        span.source == self.file
            && span.start <= self.offset
            && self.offset < span.end
            && span.end <= self.written_end
    }

    fn block(&mut self, block: &'a Block) {
        if !self.contains(block.span) {
            return;
        }
        for statement in &block.statements {
            match statement {
                Stmt::Let { value, .. }
                | Stmt::Discard { value, .. }
                | Stmt::Destructure { value, .. }
                | Stmt::Return(value)
                | Stmt::Expr(value) => self.expr(value),
                Stmt::Assign { target, value } => {
                    self.expr(target);
                    self.expr(value);
                }
                Stmt::While {
                    condition, body, ..
                } => {
                    self.expr(condition);
                    self.block(body);
                }
                Stmt::Break { value, .. } => self.optional(value.as_ref()),
                Stmt::Continue { .. } => {}
            }
        }
        self.optional(block.tail.as_deref());
    }

    fn optional(&mut self, expr: Option<&'a Expr>) {
        if let Some(expr) = expr {
            self.expr(expr);
        }
    }

    fn expr(&mut self, expr: &'a Expr) {
        if !self.contains(expr.span) {
            return;
        }
        let width = |expr: &Expr| expr.span.end - expr.span.start;
        // Equal extents are operational wrappers of one written node. Keep
        // the outer expression so its acquisition or adaptation is visible.
        if self.best.is_none_or(|best| width(expr) < width(best)) {
            self.best = Some(expr);
        }
        match &expr.kind {
            ExprKind::Pipe { input, stage, .. } => {
                self.expr(&input.value);
                self.expr(stage);
            }
            ExprKind::Sequence { prefix, terminal } => {
                for arg in prefix {
                    self.expr(&arg.value);
                }
                self.expr(terminal);
            }
            ExprKind::Copy(value)
            | ExprKind::Move(value)
            | ExprKind::Coerce(value)
            | ExprKind::Borrow(value)
            | ExprKind::Deref(value)
            | ExprKind::RepeatArray(value)
            | ExprKind::Unary(_, value)
            | ExprKind::Field(value, _)
            | ExprKind::Try { operand: value, .. } => self.expr(value),
            ExprKind::Binary(_, lhs, rhs)
            | ExprKind::Index {
                base: lhs,
                index: rhs,
            } => {
                self.expr(lhs);
                self.expr(rhs);
            }
            ExprKind::Call { target, args, .. } => {
                if let Call::Pointer(callee) = target {
                    self.expr(callee);
                }
                for arg in args {
                    self.expr(&arg.value);
                }
            }
            ExprKind::Record { fields } => {
                for (_, arg) in fields {
                    self.expr(&arg.value);
                }
            }
            ExprKind::Construct { payload, .. } => self.optional(payload.as_deref()),
            ExprKind::If {
                condition,
                then_block,
                else_block,
            } => {
                self.expr(condition);
                self.block(then_block);
                if let Some(block) = else_block {
                    self.block(block);
                }
            }
            ExprKind::Match { value, arms, .. } => {
                self.expr(value);
                for arm in arms {
                    self.optional(arm.guard.as_ref());
                    self.block(&arm.body);
                }
            }
            ExprKind::Declaration {
                value,
                candidates,
                failure,
            } => {
                self.expr(value);
                for candidate in candidates {
                    self.block(&candidate.continuation);
                }
                if let Some(failure) = failure {
                    self.block(&failure.body);
                }
            }
            ExprKind::Loop { body, .. } | ExprKind::Block(body) => self.block(body),
            ExprKind::PipeInput { .. }
            | ExprKind::NumericLiteral
            | ExprKind::Float(_)
            | ExprKind::Int(_)
            | ExprKind::Bool(_)
            | ExprKind::Bytes(_)
            | ExprKind::Unit
            | ExprKind::Local(_)
            | ExprKind::Function { .. }
            | ExprKind::VariantFunction(_) => {}
        }
    }
}
