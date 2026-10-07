use crate::ast::{Binary, Unary};
use crate::source::Span;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Ty {
    Unit,
    Never,
    I64,
    Bool,
    Bytes,
    View,
    IoError,
    List(Box<Ty>),
    Result(Box<Ty>, Box<Ty>),
    Record(usize),
    Enum(usize),
}

#[derive(Clone, Debug)]
pub(crate) struct Record {
    pub name: String,
    pub fields: Vec<(String, Ty)>,
    pub copyable: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct Enum {
    pub name: String,
    pub variants: Vec<(String, Option<Ty>)>,
    pub copyable: bool,
}

// Resolved during checking, never reclassified by native lowering. Taking
// always passes an owned value; its concrete Copy/affine representation affects
// cleanup, not whether caller storage is borrowed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Passing {
    ReadCopy,
    Shared,
    Exclusive,
    Take,
}

impl Passing {
    pub fn borrowed(self) -> bool {
        matches!(self, Self::Shared | Self::Exclusive)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Param {
    pub name: String,
    pub passing: Passing,
    pub mutable: bool,
    pub ty: Ty,
}

#[derive(Clone, Debug)]
pub(crate) struct Signature {
    pub name: String,
    pub params: Vec<Param>,
    pub result: Ty,
}

pub struct CheckedProgram {
    pub(crate) records: Vec<Record>,
    pub(crate) enums: Vec<Enum>,
    pub(crate) signatures: Vec<Signature>,
    pub(crate) functions: Vec<Function>,
    pub(crate) entry: usize,
}

impl CheckedProgram {
    pub(crate) fn copyable(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Bytes | Ty::List(_) => false,
            Ty::Record(id) => self.records[*id].copyable,
            Ty::Enum(id) => self.enums[*id].copyable,
            Ty::Result(ok, error) => self.copyable(ok) && self.copyable(error),
            _ => true,
        }
    }

    pub(crate) fn type_name(&self, ty: &Ty) -> String {
        match ty {
            Ty::Unit => "Unit".into(),
            Ty::Never => "Never".into(),
            Ty::I64 => "I64".into(),
            Ty::Bool => "Bool".into(),
            Ty::Bytes => "Bytes".into(),
            Ty::View => "View".into(),
            Ty::IoError => "IoError".into(),
            Ty::List(item) => format!("List[{}]", self.type_name(item)),
            Ty::Result(ok, error) => {
                format!("Result[{}, {}]", self.type_name(ok), self.type_name(error))
            }
            Ty::Record(id) => self.records[*id].name.clone(),
            Ty::Enum(id) => self.enums[*id].name.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Place {
    pub local: usize,
    pub fields: Vec<usize>,
}

impl Place {
    pub fn overlaps(&self, other: &Self) -> bool {
        self.local == other.local
            && self
                .fields
                .iter()
                .zip(&other.fields)
                .all(|(a, b)| a == b || *a == usize::MAX || *b == usize::MAX)
    }
}

// A parameter view refers to caller storage, not its copied descriptor slot.
// Local origins participate in storage conflicts; parameter origins survive
// descriptor copies/replacement for the duration guaranteed by the caller.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Origin {
    Local(Place),
    Parameter(usize),
}

impl Origin {
    pub fn place(&self) -> Option<&Place> {
        match self {
            Self::Local(place) => Some(place),
            Self::Parameter(_) => None,
        }
    }
}

pub(crate) struct Local {
    pub name: String,
    pub ty: Ty,
    pub mutable: bool,
    pub parameter: Option<Passing>,
    pub depth: usize,
}

pub(crate) struct Function {
    pub locals: Vec<Local>,
    pub body: Block,
}

pub(crate) struct Block {
    pub statements: Vec<Stmt>,
    pub tail: Option<Box<Expr>>,
    pub ty: Ty,
}

pub(crate) enum Stmt {
    Let { local: usize, value: Expr },
    Assign { target: Expr, value: Expr },
    Return(Expr),
    While { condition: Expr, body: Block },
    Expr(Expr),
}

pub(crate) struct Expr {
    pub ty: Ty,
    pub kind: ExprKind,
    pub span: Span,
    pub place: Option<Place>,
    pub origins: Vec<Origin>,
    pub temporary_view: bool,
}

impl Expr {
    pub fn is_value(&self) -> bool {
        match &self.kind {
            ExprKind::Local(_) | ExprKind::Field(..) => false,
            ExprKind::Call { target, .. } => match target {
                Call::Function(_) => true,
                Call::Builtin(builtin) => match builtin {
                    Builtin::ListAt => false,
                    Builtin::Bytes
                    | Builtin::List
                    | Builtin::Argument
                    | Builtin::ReadFile
                    | Builtin::PrintView
                    | Builtin::PrintI64
                    | Builtin::Len
                    | Builtin::ByteAt
                    | Builtin::Slice
                    | Builtin::View
                    | Builtin::Push
                    | Builtin::Set => true,
                },
            },
            ExprKind::Sequence { .. }
            | ExprKind::Int(_)
            | ExprKind::Bool(_)
            | ExprKind::Bytes(_)
            | ExprKind::Unit
            | ExprKind::Copy(_)
            | ExprKind::Move(_)
            | ExprKind::Unary(..)
            | ExprKind::Binary(..)
            | ExprKind::Record { .. }
            | ExprKind::Construct { .. }
            | ExprKind::Try(_)
            | ExprKind::If { .. }
            | ExprKind::Match { .. }
            | ExprKind::Block(_) => true,
        }
    }
}

pub(crate) enum ExprKind {
    // Completed argument/field preparations stay owned or borrowed until the
    // terminal expression exits; the enclosing operation is never invoked.
    Sequence {
        prefix: Vec<Expr>,
        passes: Vec<Passing>,
        terminal: Box<Expr>,
    },
    Int(i64),
    Bool(bool),
    Bytes(Vec<u8>),
    Unit,
    Local(usize),
    Copy(Box<Expr>),
    Move(Box<Expr>),
    Unary(Unary, Box<Expr>),
    Binary(Binary, Box<Expr>, Box<Expr>),
    Field(Box<Expr>, usize),
    Call {
        target: Call,
        args: Vec<Expr>,
        passes: Vec<Passing>,
    },
    Record {
        id: usize,
        fields: Vec<(usize, Expr)>,
    },
    Construct {
        tag: Tag,
        payload: Option<Box<Expr>>,
    },
    Try(Box<Expr>),
    If {
        condition: Box<Expr>,
        then_block: Block,
        else_block: Option<Block>,
    },
    Match {
        value: Box<Expr>,
        arms: Vec<Arm>,
    },
    Block(Block),
}

#[derive(Clone, Copy)]
pub(crate) enum Call {
    Function(usize),
    Builtin(Builtin),
}

#[derive(Clone, Copy)]
pub(crate) enum Builtin {
    Bytes,
    List,
    Argument,
    ReadFile,
    PrintView,
    PrintI64,
    Len,
    ByteAt,
    ListAt,
    Slice,
    View,
    Push,
    Set,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tag {
    Ok,
    Err,
    Variant { id: usize, variant: usize },
    IoError(usize),
}

pub(crate) struct Arm {
    pub tag: Tag,
    pub binding: Option<usize>,
    pub body: Block,
}

pub(crate) const IO_VARIANTS: &[&str] = &["Argument", "Open", "Read", "TooLarge", "Write"];
