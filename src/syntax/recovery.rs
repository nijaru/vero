//! Written syntax retained independently of the declarations admitted to HIR.
use super::ast::{ExprKind, TypeArgument, TypeKind};
use crate::diag::Span;

#[derive(Clone, Debug, PartialEq)]
pub enum Parent {
    Module,
    Member(String),
    Uncertain,
}

#[derive(Clone, Debug)]
pub struct Header {
    pub name: String,
    pub selection: Span,
    pub signature: Span,
    pub extent: Span,
    pub parent: Parent,
    pub receiver: bool,
}

#[derive(Clone, Debug)]
pub struct Transfer {
    pub token: Span,
    pub operand: Option<Span>,
    pub incomplete: bool,
    pub owner: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Handler {
    pub value: Option<Span>,
    pub pattern: Span,
    pub body: Span,
    pub anchor: Span,
    pub uncertain: bool,
}

#[derive(Clone, Debug)]
pub struct ErrorNode {
    pub span: Span,
    pub openers: Vec<Span>,
}

#[derive(Clone, Debug)]
pub enum Role {
    Closure {
        complete: bool,
        parameters: Vec<Span>,
        result: Option<Span>,
        captures: bool,
        expression: Option<Span>,
    },
    IndexedCallee,
    SpecializedCallee,
    ContinuedMember,
    ForLet,
    ForIn,
    Argument(ArgumentForm),
}

#[derive(Clone, Copy, Debug)]
pub enum ArgumentForm {
    Path,
    Applied,
    ScalarApplication,
    AdditionApplication,
    MultiplicationApplication,
    ConstAddition,
    Const,
    ConstIndex,
    DamagedApplied,
    DamagedConst,
    DamagedUnknown,
    Other,
}
impl ArgumentForm {
    pub(super) fn of(arg: &TypeArgument, damaged: bool) -> Self {
        if let TypeArgument::Type(ty) = arg
            && matches!(
                ty.kind,
                TypeKind::BorrowedRange(_) | TypeKind::RangeView { .. }
            )
        {
            return if damaged {
                Self::DamagedApplied
            } else {
                Self::Applied
            };
        }
        if damaged {
            return match arg {
                TypeArgument::Type(ty) if matches!(&ty.kind, TypeKind::Path(path) if path.iter().any(|s| !s.arguments.is_empty())) => {
                    Self::DamagedApplied
                }
                TypeArgument::Constant(_) => Self::DamagedConst,
                _ => Self::DamagedUnknown,
            };
        }
        match arg {
            TypeArgument::PathArg(_) => Self::Path,
            TypeArgument::Type(ty) => {
                let TypeKind::Path(path) = &ty.kind else {
                    return Self::Other;
                };
                let Some(last) = path.last() else {
                    return Self::Other;
                };
                let mut form = Self::Applied;
                for argument in &last.arguments {
                    if let TypeArgument::Constant(e) = argument {
                        match e.kind {
                            ExprKind::Binary("+", ..) => return Self::AdditionApplication,
                            ExprKind::Binary("*", ..) => return Self::MultiplicationApplication,
                            ExprKind::Literal(_) => form = Self::ScalarApplication,
                            _ => (),
                        }
                    }
                }
                form
            }
            TypeArgument::Constant(e) if matches!(e.kind, ExprKind::Binary("+", ..)) => {
                Self::ConstAddition
            }
            TypeArgument::Constant(e) if matches!(e.kind, ExprKind::Index(..)) => Self::ConstIndex,
            TypeArgument::Constant(_) => Self::Const,
            _ => Self::Other,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Recovery {
    pub symbols: Vec<(String, u8, Span, Span)>,
    pub headers: Vec<Header>,
    pub transfers: Vec<Transfer>,
    pub arms: Vec<Span>,
    /// Pattern start and scrutinee, including arms still being edited.
    pub match_heads: Vec<(Span, Span)>,
    pub catches: Vec<Handler>,
    pub roles: Vec<(Role, Span)>,
    pub withheld: Vec<String>,
    pub errors: Vec<ErrorNode>,
}
impl Recovery {
    pub(super) fn compete(&mut self, start: Span, end: Span) {
        for transfer in &mut self.transfers {
            if start.start < transfer.token.start && transfer.token.end <= end.end {
                transfer.owner = None;
            }
        }
    }

    #[cfg(candidate_facts)]
    pub fn observe(&self) -> serde_json::Value {
        use serde_json::json;
        let range = |s: Span| [s.start, s.end];
        let mut roles = Vec::new();
        for (role, site) in &self.roles {
            let label = match role {
                Role::Closure {
                    complete: false,
                    parameters,
                    result,
                    ..
                } => {
                    roles.push(("incomplete-header", range(*site)));
                    roles.extend(parameters.iter().map(|s| ("written-parameter", range(*s))));
                    if let Some(s) = result {
                        roles.push(("written-result", range(*s)));
                    }
                    continue;
                }
                Role::Closure {
                    expression: Some(body),
                    captures,
                    parameters,
                    ..
                } => {
                    let kind = if !captures {
                        "expression-closure"
                    } else {
                        match parameters.len() {
                            0 => "nullary",
                            1 => "unary",
                            _ => "expression-closure",
                        }
                    };
                    roles.push((kind, range(site.join(*body))));
                    continue;
                }
                Role::Closure { .. } => "closure",
                Role::IndexedCallee => "index",
                Role::SpecializedCallee => "specialize",
                Role::ContinuedMember => "member",
                Role::ForLet => "for-let",
                Role::ForIn => "for-in",
                Role::Argument(form) => match form {
                    ArgumentForm::Path => "path",
                    ArgumentForm::Applied => "applied",
                    ArgumentForm::ScalarApplication => "applied-scalar",
                    ArgumentForm::AdditionApplication => "applied-const-add",
                    ArgumentForm::Const => "const",
                    ArgumentForm::ConstIndex => "const-index",
                    ArgumentForm::ConstAddition => "const-add",
                    ArgumentForm::MultiplicationApplication => "applied-const-mul",
                    ArgumentForm::DamagedApplied => "damaged-applied",
                    ArgumentForm::DamagedConst => "damaged-const",
                    ArgumentForm::DamagedUnknown => "damaged-unknown",
                    ArgumentForm::Other => continue,
                },
            };
            roles.push((label, range(*site)));
        }
        let headers: Vec<_> = self
            .headers
            .iter()
            .map(|h| {
                let parent = match &h.parent {
                    Parent::Module => "module",
                    Parent::Member(s) => s,
                    Parent::Uncertain => "Uncertain",
                };
                (range(h.signature), parent)
            })
            .collect();
        let mut transfers: Vec<_> = self
            .transfers
            .iter()
            .map(|t| {
                let operand = if t.incomplete {
                    json!("Uncertain")
                } else {
                    json!(t.operand.map(range))
                };
                (
                    range(t.token),
                    operand,
                    t.owner.as_deref().unwrap_or("Uncertain"),
                )
            })
            .collect();
        transfers.sort_by_key(|x| x.0);
        let catches: Vec<_> = self
            .catches
            .iter()
            .map(|c| {
                let value = c.value.map_or(json!("Uncertain"), |v| json!(range(v)));
                let handler = if c.uncertain {
                    json!(["Uncertain", range(c.anchor)])
                } else {
                    json!(range(c.body))
                };
                (value, range(c.pattern), handler)
            })
            .collect();
        json!({"headers":headers,"transfers":transfers,"arms":self.arms.iter().copied().map(range).collect::<Vec<_>>(),
               "catches":catches,"roles":roles,"withheld":self.withheld})
    }
}
