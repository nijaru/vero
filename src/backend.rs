//! Native Rust lowering. Only checked IR supplies executable semantics.
use crate::ast::{Binary, Mode, Unary};
use crate::ir::{
    Arm, Block, Builtin, Call, CheckedProgram, Expr, ExprKind, Function, Stmt, Tag, Ty,
};
use std::fmt::Write;

pub(crate) fn emit(program: &CheckedProgram) -> String {
    // Grouping, IR-defined names, and an embedded complete runtime are
    // deliberate in generated code, not diagnostics about the source program.
    let mut out = String::from("#![allow(non_camel_case_types, unused_parens, dead_code)]\n");
    out.push_str(include_str!("native_runtime.rs"));
    out.push('\n');
    for (id, record) in program.records.iter().enumerate() {
        derives(&mut out, program.copyable(&Ty::Record(id)));
        writeln!(out, "struct k_record_{id} {{").unwrap();
        for (field, (_, ty)) in record.fields.iter().enumerate() {
            writeln!(out, "    f_{field}: {},", native_type(ty)).unwrap();
        }
        out.push_str("}\n");
    }
    for (id, enumeration) in program.enums.iter().enumerate() {
        derives(&mut out, program.copyable(&Ty::Enum(id)));
        writeln!(out, "enum k_enum_{id} {{").unwrap();
        for (variant, (_, payload)) in enumeration.variants.iter().enumerate() {
            match payload {
                Some(ty) => writeln!(out, "    V{variant}({}),", native_type(ty)).unwrap(),
                None => writeln!(out, "    V{variant},").unwrap(),
            }
        }
        out.push_str("}\n");
    }
    for (id, function) in program.functions.iter().enumerate() {
        let signature = &program.signatures[id];
        let emitter = Emitter { program, function };
        write!(out, "fn k_fn_{id}(").unwrap();
        let parameters = function
            .locals
            .iter()
            .enumerate()
            .filter(|(_, local)| local.parameter.is_some());
        assert_eq!(
            function
                .locals
                .iter()
                .filter(|local| local.parameter.is_some())
                .count(),
            signature.params.len(),
            "checked parameter locals match the signature"
        );
        for (position, ((local, info), (_, mode, ty))) in
            parameters.zip(&signature.params).enumerate()
        {
            if position != 0 {
                out.push_str(", ");
            }
            let native = native_type(ty);
            let param_type = match mode {
                Mode::Read if !program.copyable(ty) => format!("&{native}"),
                Mode::Mut => format!("&mut {native}"),
                Mode::Read | Mode::Take => native,
            };
            let mutable = if info.mutable { "mut " } else { "" };
            write!(out, "{mutable}v_{local}: {param_type}").unwrap();
        }
        writeln!(
            out,
            ") -> {} {}",
            if signature.result == Ty::Never {
                "!".into()
            } else {
                native_type(&signature.result)
            },
            emitter.block(&function.body)
        )
        .unwrap();
    }
    let entry = program.entry;
    out.push_str("fn main() -> std::process::ExitCode {\n");
    match &program.signatures[entry].result {
        Ty::I64 => writeln!(out, "    kr_exit(k_fn_{entry}())").unwrap(),
        Ty::Result(ok, error) if **ok == Ty::I64 && **error == Ty::IoError => {
            writeln!(out, "    match k_fn_{entry}() {{ Ok(code) => kr_exit(code), Err(error) => kr_error_exit(error) }}").unwrap();
        }
        _ => unreachable!("checked entry must return I64 or Result[I64, IoError]"),
    }
    out.push_str("}\n");
    out
}

fn derives(out: &mut String, copyable: bool) {
    out.push_str(if copyable {
        "#[derive(Debug, PartialEq, Eq, Copy, Clone)]\n"
    } else {
        "#[derive(Debug, PartialEq, Eq)]\n"
    });
}

fn native_type(ty: &Ty) -> String {
    match ty {
        Ty::Unit => "()".into(),
        // Stable Rust permits ! only as a function result. Infallible gives
        // uninhabited value/storage positions the same representation contract.
        Ty::Never => "std::convert::Infallible".into(),
        Ty::I64 => "i64".into(),
        Ty::Bool => "bool".into(),
        Ty::Bytes => "KrBytes".into(),
        Ty::View => "&[u8]".into(),
        Ty::IoError => "KrIoError".into(),
        Ty::List(item) => format!("Vec<{}>", native_type(item)),
        Ty::Result(ok, error) => format!("Result<{}, {}>", native_type(ok), native_type(error)),
        Ty::Record(id) => format!("k_record_{id}"),
        Ty::Enum(id) => format!("k_enum_{id}"),
    }
}

struct Emitter<'a> {
    program: &'a CheckedProgram,
    function: &'a Function,
}

impl Emitter<'_> {
    fn block(&self, block: &Block) -> String {
        let mut out = String::from("{\n");
        for statement in &block.statements {
            match statement {
                Stmt::Let { local, value } => {
                    let mutable = if self.function.locals[*local].mutable {
                        "mut "
                    } else {
                        ""
                    };
                    let ty = &self.function.locals[*local].ty;
                    writeln!(
                        out,
                        "let {mutable}v_{local}: {} = {};",
                        native_type(ty),
                        self.expr(value)
                    )
                    .unwrap();
                }
                Stmt::Assign { target, value } => {
                    writeln!(out, "{} = {};", self.place(target), self.expr(value)).unwrap();
                }
                Stmt::Return(value) => writeln!(out, "return {};", self.expr(value)).unwrap(),
                Stmt::While { condition, body } => {
                    writeln!(out, "while {} {}", self.expr(condition), self.block(body)).unwrap();
                }
                Stmt::Expr(value) => writeln!(out, "{};", self.expr(value)).unwrap(),
            }
        }
        if let Some(tail) = &block.tail {
            writeln!(out, "{}", self.expr(tail)).unwrap();
        }
        out.push('}');
        out
    }

    fn expr(&self, expr: &Expr) -> String {
        self.expression(expr, true)
    }

    fn place(&self, expr: &Expr) -> String {
        self.expression(expr, false)
    }

    fn expression(&self, expr: &Expr, value_context: bool) -> String {
        let value = match &expr.kind {
            ExprKind::Sequence {
                prefix,
                modes,
                terminal,
            } => {
                assert_eq!(prefix.len(), modes.len(), "checked preparation modes");
                assert_eq!(terminal.ty, Ty::Never, "checked sequence terminates");
                // One tuple evaluation keeps borrowed temporary owners alive
                // through the terminal operand, just like ordinary call arguments.
                let mut values = prefix
                    .iter()
                    .zip(modes)
                    .map(|(value, mode)| self.argument(value, *mode))
                    .collect::<Vec<_>>();
                values.push(self.expr(terminal));
                format!("match ({},) {{}}", values.join(", "))
            }
            ExprKind::Int(value) => format!("{value}i64"),
            ExprKind::Bool(value) => value.to_string(),
            ExprKind::Bytes(bytes) => {
                let bytes = bytes
                    .iter()
                    .map(|byte| format!("\\x{byte:02x}"))
                    .collect::<String>();
                format!("b\"{bytes}\" as &[u8]")
            }
            ExprKind::Unit => "()".into(),
            ExprKind::Local(id) => {
                let local = &self.function.locals[*id];
                match local.parameter {
                    Some(Mode::Mut) => format!("*v_{id}"),
                    Some(Mode::Read) if !self.program.copyable(&local.ty) => format!("*v_{id}"),
                    _ => format!("v_{id}"),
                }
            }
            // A block tail forces a value rather than a place, even when a
            // surrounding match uses only wildcard patterns. The owner then
            // belongs to the scrutinee temporary, not its old local scope.
            ExprKind::Move(value) => format!("{{ {} }}", self.expr(value)),
            ExprKind::Unary(Unary::Neg, value) => format!("kr_neg({})", self.expr(value)),
            ExprKind::Unary(Unary::Not, value) => format!("!{}", self.expr(value)),
            ExprKind::Binary(op, left, right) => self.binary(*op, left, right),
            ExprKind::Field(value, field) => format!("{}.f_{field}", self.place(value)),
            ExprKind::Call {
                target,
                args,
                modes,
            } => self.call(*target, args, modes, &expr.ty),
            ExprKind::Record { id, fields } => {
                // Rust evaluates struct initializers once, in written order,
                // including when that order differs from field declaration.
                let fields = fields
                    .iter()
                    .map(|(id, value)| format!("f_{id}: {}", self.expr(value)))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("k_record_{id} {{ {fields} }}")
            }
            ExprKind::Construct { tag, payload } => {
                let constructor = match tag {
                    Tag::Ok | Tag::Err => {
                        let Ty::Result(ok, error) = &expr.ty else {
                            unreachable!("checked result constructor type")
                        };
                        format!(
                            "Result::<{}, {}>::{}",
                            native_type(ok),
                            native_type(error),
                            native_tag(*tag)
                        )
                    }
                    Tag::Variant { .. } | Tag::IoError(_) => native_tag(*tag),
                };
                match payload {
                    Some(value) => format!("{constructor}({})", self.expr(value)),
                    None => match tag {
                        Tag::Ok | Tag::Err => format!("{constructor}(())"),
                        Tag::Variant { .. } | Tag::IoError(_) => constructor,
                    },
                }
            }
            // Native ? returns the checked identical error type and drops all
            // initialized owners in the function's lexical scopes.
            ExprKind::Try(value) => format!("{}?", self.expr(value)),
            ExprKind::If {
                condition,
                then_block,
                else_block,
            } => {
                let mut out = format!("if {} {}", self.expr(condition), self.block(then_block));
                if let Some(block) = else_block {
                    write!(out, " else {}", self.block(block)).unwrap();
                }
                out
            }
            ExprKind::Match { value, arms } => {
                let arms = arms
                    .iter()
                    .map(|arm| self.arm(arm))
                    .collect::<Vec<_>>()
                    .join("\n");
                format!("match {} {{\n{arms}\n}}", self.expr(value))
            }
            ExprKind::Block(block) => self.block(block),
        };
        // Eliminate an uninhabited stored value to native ! so checked Never
        // expressions coerce in every value context, including block tails.
        let value = if value_context && expr.ty == Ty::Never {
            format!("match ({value}) {{}}")
        } else {
            value
        };
        let span = expr.span;
        format!(
            "(/* source {}:{}..{} */ {value})",
            span.source, span.start, span.end
        )
    }

    fn arm(&self, arm: &Arm) -> String {
        let tag = native_tag(arm.tag);
        let pattern = if let Some(local) = arm.binding {
            let mutable = if self.function.locals[local].mutable {
                "mut "
            } else {
                ""
            };
            format!("{tag}({mutable}v_{local})")
        } else {
            let has_payload = match arm.tag {
                Tag::Ok | Tag::Err => true,
                Tag::Variant { id, variant } => {
                    self.program.enums[id].variants[variant].1.is_some()
                }
                Tag::IoError(_) => false,
            };
            if has_payload {
                format!("{tag}(_)")
            } else {
                tag
            }
        };
        format!("{pattern} => {},", self.block(&arm.body))
    }

    fn binary(&self, op: Binary, left: &Expr, right: &Expr) -> String {
        let left = self.expr(left);
        let right = self.expr(right);
        let helper = match op {
            Binary::Add => Some("kr_add"),
            Binary::Sub => Some("kr_sub"),
            Binary::Mul => Some("kr_mul"),
            Binary::Div => Some("kr_div"),
            Binary::Rem => Some("kr_rem"),
            Binary::Eq
            | Binary::Ne
            | Binary::Lt
            | Binary::Le
            | Binary::Gt
            | Binary::Ge
            | Binary::And
            | Binary::Or => None,
        };
        if let Some(helper) = helper {
            return format!("{helper}({left}, {right})");
        }
        let op = match op {
            Binary::Eq => "==",
            Binary::Ne => "!=",
            Binary::Lt => "<",
            Binary::Le => "<=",
            Binary::Gt => ">",
            Binary::Ge => ">=",
            Binary::And => "&&",
            Binary::Or => "||",
            Binary::Add | Binary::Sub | Binary::Mul | Binary::Div | Binary::Rem => unreachable!(),
        };
        // Native boolean operators preserve conditional evaluation of the RHS.
        format!("{left} {op} {right}")
    }

    fn argument(&self, arg: &Expr, mode: Mode) -> String {
        let value = if mode == Mode::Mut {
            self.place(arg)
        } else {
            self.expr(arg)
        };
        match mode {
            Mode::Read if !self.program.copyable(&arg.ty) => format!("&{value}"),
            Mode::Mut => format!("&mut {value}"),
            Mode::Read | Mode::Take => value,
        }
    }

    fn call(&self, target: Call, args: &[Expr], modes: &[Mode], result: &Ty) -> String {
        assert_eq!(
            args.len(),
            modes.len(),
            "checked calls have one mode per argument"
        );
        let arguments = args
            .iter()
            .zip(modes)
            .map(|(arg, mode)| self.argument(arg, *mode))
            .collect::<Vec<_>>()
            .join(", ");
        // Functions, rather than expanded receiver expressions, ensure every
        // receiver and argument is evaluated once and left-to-right.
        let name = match target {
            Call::Function(id) => format!("k_fn_{id}"),
            Call::Builtin(builtin) => match builtin {
                Builtin::Bytes => "kr_bytes".into(),
                Builtin::List => {
                    let Ty::List(item) = result else {
                        unreachable!("checked List output type")
                    };
                    return format!("Vec::<{}>::from([{arguments}])", native_type(item));
                }
                Builtin::Argument => "kr_argument".into(),
                Builtin::ReadFile => "kr_read_file".into(),
                Builtin::PrintView => "kr_print_view".into(),
                Builtin::PrintI64 => "kr_print_i64".into(),
                Builtin::Len => match args[0].ty {
                    Ty::Bytes => "kr_bytes_len".into(),
                    Ty::View | Ty::List(_) => "kr_len".into(),
                    _ => unreachable!("checked Len receiver"),
                },
                Builtin::At => match args[0].ty {
                    Ty::Bytes => "kr_bytes_at".into(),
                    Ty::View => "kr_view_at".into(),
                    Ty::List(_) => return format!("(*kr_at({arguments}))"),
                    _ => unreachable!("checked At receiver"),
                },
                Builtin::Slice => match args[0].ty {
                    Ty::Bytes => "kr_bytes_slice".into(),
                    Ty::View => "kr_slice".into(),
                    _ => unreachable!("checked Slice receiver"),
                },
                Builtin::View => "kr_view".into(),
                Builtin::Push => match args[0].ty {
                    Ty::Bytes => "kr_bytes_push".into(),
                    Ty::List(_) => "kr_push".into(),
                    _ => unreachable!("checked Push receiver"),
                },
                Builtin::Set => "kr_bytes_set".into(),
            },
        };
        format!("{name}({arguments})")
    }
}

fn native_tag(tag: Tag) -> String {
    match tag {
        Tag::Ok => "Ok".into(),
        Tag::Err => "Err".into(),
        Tag::Variant { id, variant } => format!("k_enum_{id}::V{variant}"),
        Tag::IoError(index) => format!("KrIoError::{}", crate::ir::IO_VARIANTS[index]),
    }
}
