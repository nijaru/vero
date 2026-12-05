//! Resolved types, operations, acquisitions, and cleanup for inspection and lowering.

mod check;
pub mod inspect;
mod ownership;
pub mod types;

pub use check::check_package;
pub use types::{Origin, OriginSet, ParamIntent, Type};

use crate::diag::{FileId, Span};
use serde::Serialize;
use std::path::PathBuf;

macro_rules! ids {
    ($($id:ident),*) => {$(
        #[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
        pub struct $id(pub usize);
    )*};
}
ids!(
    StructId, EnumId, ConstId, FnId, LocalId, ExprId, LoopId, DeferId
);

#[derive(Debug, Default)]
pub struct CheckedProgram {
    pub modules: Vec<CheckedModule>,
    pub structs: Vec<CheckedStruct>,
    pub enums: Vec<CheckedEnum>,
    pub consts: Vec<CheckedConst>,
    pub functions: Vec<CheckedFunction>,
    pub tests: Vec<CheckedTest>,
    pub entry: Option<FnId>,
    pub inspected_exprs: Vec<InspectedExpr>,
}

#[derive(Debug)]
pub struct CheckedModule {
    pub path: PathBuf,
    pub package_id: PathBuf,
    pub module_id: String,
    pub files: Vec<FileId>,
    pub exports: Vec<(String, Declaration)>,
}

#[derive(Clone, Copy, Debug)]
pub enum Declaration {
    Struct(StructId),
    Enum(EnumId),
    Const(ConstId),
    Function(FnId),
}

#[derive(Debug)]
pub struct CheckedStruct {
    pub name: String,
    pub is_pub: bool,
    pub is_view: bool,
    pub is_copy: bool,
    pub is_debug: bool,
    pub fields: Vec<CheckedField>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct CheckedField {
    pub name: String,
    pub is_pub: bool,
    pub ty: Type,
    pub span: Span,
}

#[derive(Debug)]
pub struct CheckedEnum {
    pub name: String,
    pub is_pub: bool,
    pub is_copy: bool,
    pub is_debug: bool,
    pub variants: Vec<CheckedVariant>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct CheckedVariant {
    pub name: String,
    pub payload: VariantPayload,
}

#[derive(Clone, Debug)]
pub enum VariantPayload {
    Unit,
    Tuple(Vec<Type>),
    Record(Vec<CheckedField>),
}

#[derive(Debug)]
pub struct CheckedConst {
    pub name: String,
    pub is_pub: bool,
    pub ty: Type,
    pub value: Constant,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Constant {
    Integer(i128),
    Float(f64),
    Bool(bool),
    Str(String),
    Bytes(Vec<u8>),
}

#[derive(Clone, Debug)]
pub struct CheckedParam {
    pub local: LocalId,
    pub name: String,
    pub intent: ParamIntent,
    pub ty: Type,
    pub span: Span,
}

#[derive(Debug)]
pub struct CheckedFunction {
    pub name: String,
    pub inherent_on: Option<Type>,
    pub is_pub: bool,
    pub params: Vec<CheckedParam>,
    /// Success type for a written fallible header, otherwise the full return type.
    pub return_ty: Type,
    pub result_header_err: Option<Type>,
    pub from_params: Vec<usize>,
    pub locals: Vec<CheckedLocal>,
    pub body: CheckedBlock,
    pub may_suspend: bool,
    pub span: Span,
}

impl CheckedFunction {
    pub fn call_type(&self) -> Type {
        match &self.result_header_err {
            Some(err) => Type::result(self.return_ty.clone(), err.clone()),
            None => self.return_ty.clone(),
        }
    }
}

#[derive(Debug)]
pub struct CheckedTest {
    pub name: String,
    pub id_json: String,
    pub err_ty: Option<Type>,
    pub locals: Vec<CheckedLocal>,
    pub body: CheckedBlock,
    pub span: Span,
}

#[derive(Debug)]
pub struct CheckedLocal {
    pub name: String,
    pub ty: Type,
    pub mutable: bool,
    pub borrowed: bool,
    pub span: Span,
}

#[derive(Debug)]
pub struct InspectedExpr {
    pub span: Span,
    pub ty: Type,
    pub origins: OriginSet,
    pub loans: Vec<CheckedLoan>,
    pub acquisition: Option<Acquisition>,
    pub call: Option<CallTarget>,
    pub arguments: Vec<Acquisition>,
}

#[derive(Clone, Debug)]
pub struct CheckedBlock {
    pub span: Span,
    pub statements: Vec<CheckedStmt>,
    pub tail: Option<Box<CheckedExpr>>,
    pub ty: Type,
    pub cleanup: Vec<CleanupStep>,
    pub exit: Option<Exit>,
}

#[derive(Clone, Debug)]
pub enum CheckedStmt {
    Bind {
        pattern: CheckedPattern,
        value: CheckedExpr,
        otherwise: Option<CheckedBlock>,
    },
    Assign {
        place: CheckedPlace,
        op: Option<BinaryOp>,
        value: CheckedExpr,
    },
    Defer(DeferId, CheckedExpr),
    Expression(CheckedExpr),
}

#[derive(Clone, Debug)]
pub struct CheckedExpr {
    pub id: ExprId,
    pub span: Span,
    pub ty: Type,
    pub origins: OriginSet,
    pub loans: Vec<CheckedLoan>,
    pub acquisition: Option<Acquisition>,
    pub kind: CheckedExprKind,
}

#[derive(Clone, Debug)]
pub enum CheckedExprKind {
    Literal(Constant),
    Const(ConstId),
    Place(CheckedPlace),
    Block(CheckedBlock),
    Tuple(Vec<CheckedExpr>),
    Array(Vec<CheckedExpr>),
    Repeat(Box<CheckedExpr>, u64),
    Record(StructId, Vec<(usize, CheckedExpr)>),
    Variant(VariantId, Vec<(usize, CheckedExpr)>),
    Project(Box<CheckedExpr>, Projection),
    Call(CallTarget, Vec<CheckedArgument>),
    Unary(UnaryOp, Box<CheckedExpr>),
    Binary(BinaryOp, Box<CheckedExpr>, Box<CheckedExpr>),
    Range {
        inclusive: bool,
        start: Option<Box<CheckedExpr>>,
        end: Option<Box<CheckedExpr>>,
    },
    Propagate {
        value: Box<CheckedExpr>,
        failure: Option<Exit>,
        cleanup: Vec<CleanupStep>,
    },
    Catch(Box<CheckedExpr>, Box<CheckedArm>),
    Coalesce(Box<CheckedExpr>, Box<CheckedExpr>),
    If(
        Box<CheckedCondition>,
        CheckedBlock,
        Option<Box<CheckedExpr>>,
        Vec<CleanupStep>,
    ),
    Match(Box<CheckedExpr>, Vec<CheckedArm>),
    Loop(LoopId, Box<CheckedLoopHead>, CheckedBlock, Vec<CleanupStep>),
    Transfer {
        exit: Exit,
        value: Option<Box<CheckedExpr>>,
        cleanup: Vec<CleanupStep>,
    },
}

#[derive(Clone, Debug)]
pub struct CheckedPlace {
    pub root: LocalId,
    pub projections: Vec<Projection>,
    pub ty: Type,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum Projection {
    Field(usize),
    Index(Box<CheckedExpr>),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Acquisition {
    Read,
    Mut,
    Copy,
    Move,
    Span,
    MutSpan,
    MatchRead,
}

/// A checked region carried by an expression or prepared argument.
/// A dynamic index covers every possible element at that projection.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize)]
pub struct CheckedLoan {
    pub root: LocalId,
    pub path: Vec<LoanProjection>,
    pub exclusive: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LoanProjection {
    Field(usize),
    Variant(VariantId),
    Index(Option<i128>),
    Split { operation: ExprId, right: bool },
    Referent,
}

#[derive(Clone, Debug)]
pub struct CheckedArgument {
    pub parameter: usize,
    pub acquisition: Acquisition,
    pub value: CheckedExpr,
}

#[derive(Clone, Debug)]
pub enum CheckedCondition {
    Value(CheckedExpr),
    Let(CheckedPattern, CheckedExpr),
}

#[derive(Clone, Debug)]
pub enum CheckedLoopHead {
    Loop,
    While(CheckedCondition),
    For(CheckedPattern, CheckedExpr),
}

#[derive(Clone, Debug)]
pub struct CheckedArm {
    pub pattern: CheckedPattern,
    pub guard: Option<CheckedExpr>,
    pub body: CheckedExpr,
    pub cleanup: Vec<CleanupStep>,
}

#[derive(Clone, Debug)]
pub struct CheckedPattern {
    pub ty: Type,
    pub span: Span,
    pub kind: CheckedPatternKind,
}

#[derive(Clone, Debug)]
pub enum CheckedPatternKind {
    Wildcard,
    Bind(LocalId),
    Literal(Constant),
    Tuple(Vec<CheckedPattern>),
    Record(StructId, Vec<(usize, CheckedPattern)>),
    Variant(VariantId, Vec<(usize, CheckedPattern)>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VariantId {
    Enum(EnumId, usize),
    None,
    Some,
    Ok,
    Err,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    Return,
    ReturnOk,
    ReturnNone,
    ReturnErr,
    Fail,
    Break(LoopId),
    Continue(LoopId),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CleanupStep {
    ProtectOutgoing,
    RunDefer(DeferId),
    DropInitialized(LocalId),
    ReleaseArgument(ExprId),
}

#[derive(Clone, Debug)]
pub enum CallTarget {
    Function(FnId),
    Builtin(BuiltinOp),
}

#[derive(Clone, Debug)]
pub enum BuiltinOp {
    Assert,
    Drop,
    Min,
    Max,
    Len,
    IsEmpty,
    Span,
    SpanMut,
    Get,
    Slice {
        fallible: bool,
    },
    SplitAt,
    AsBytes,
    ReadEndian {
        width: u8,
        little: bool,
        fallible: bool,
    },
    Convert {
        target: Type,
        fallible: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Shl,
    Shr,
    BitAnd,
    BitOr,
    BitXor,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

#[derive(Clone, Copy, Debug)]
pub enum UnaryOp {
    Negate,
    BitNot,
    Not,
}

impl CheckedExpr {
    fn place(&self) -> Option<&CheckedPlace> {
        match &self.kind {
            CheckedExprKind::Place(place) => Some(place),
            _ => None,
        }
    }
}
