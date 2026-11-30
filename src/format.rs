//! Source layout is directed by the ordinary AST; original tokens retain trivia,
//! literal spelling, newline boundaries, and explicit value discards.
mod layout;
mod plan;

use crate::{lexer, parser, source::Result};

pub fn format(text: &str) -> Result<String> {
    let (tokens, comments) = lexer::lex_with_comments(text, 0)?;
    let mut layout = layout::Tokens::new(&tokens);
    let module = parser::parse_tokens(tokens)?;
    layout.validated();
    let plan = plan::Plan::new(&module, &layout);
    Ok(layout.render(text, &comments, &plan))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::{Binary, Decl, ExprKind, StmtKind};

    #[test]
    fn formatting_preserves_omitted_and_written_result_annotations() {
        for (source, expected) in [
            ("fn action(){}", "fn action() {\n}\n"),
            ("fn action()->void{}", "fn action() -> void {\n}\n"),
            ("fn action()->(){}", "fn action() -> () {\n}\n"),
        ] {
            let formatted = format(source).unwrap();
            assert_eq!(formatted, expected);
            assert_eq!(format(&formatted).unwrap(), formatted);
        }
        let source = "impl Drop for Item{fn drop(self:mut Item)->void{}}";
        let formatted = format(source).unwrap();
        assert!(formatted.contains("-> void"));
        assert_eq!(format(&formatted).unwrap(), formatted);
    }

    #[test]
    fn associated_bound_equalities_round_trip() {
        let source = "pub trait Convert{type Iter:protocol.Iterator[Item=Self.Item];type Item}";
        let formatted = format(source).unwrap();
        assert!(
            formatted.contains("type Iter: protocol.Iterator[Item = Self.Item];"),
            "{formatted}"
        );
        assert_eq!(format(&formatted).unwrap(), formatted);
    }

    #[test]
    fn negation_layout_preserves_comparison_scope() {
        let formatted = format("fn f(a:i64,b:i64,c:bool)->bool{not a<b and c}").unwrap();
        assert!(formatted.contains("not a < b and c"));
        assert_eq!(format(&formatted).unwrap(), formatted);
    }

    #[test]
    fn dereference_spacing_is_distinct_from_multiplication() {
        let formatted = format("fn f(p:ref ref i64)->i64{deref deref p*2}").unwrap();
        assert!(formatted.contains("deref deref p * 2"));
        assert_eq!(format(&formatted).unwrap(), formatted);
    }

    #[test]
    fn contextual_cases_use_prefix_spacing_without_changing_member_dots() {
        let source = "fn f()->E{let .Some(.A)=E.Some(.A);return (.Some(.A))}";
        let expected =
            "fn f() -> E {\n    let .Some(.A) = E.Some(.A);\n    return (.Some(.A))\n}\n";
        let formatted = format(source).unwrap();
        assert_eq!(formatted, expected);
        assert_eq!(format(&formatted).unwrap(), formatted);
        let matched = format("fn f()->E{match .A{.A=>{.A}}}").unwrap();
        assert!(matched.contains("match .A {"));
    }

    #[test]
    fn expression_match_arms_stay_compact() {
        let source = "fn f(x:Option[i64])->i64{match x{Some(n) if n>0=>n, # positive\n_=>{0}}}";
        let formatted = format(source).unwrap();
        assert!(
            formatted.contains("Some(n) if n > 0 => n, # positive\n"),
            "{formatted}"
        );
        assert!(formatted.contains("_ => {\n"), "{formatted}");
        assert_eq!(format(&formatted).unwrap(), formatted);
    }

    #[test]
    fn infix_continuation_preserves_statement_boundaries_and_trivia() {
        let formatted = format("fn f()->i64{let n=1+ # keep\n2*\n3\nn}").unwrap();
        assert!(formatted.contains("let n = 1 + # keep\n"), "{formatted}");
        assert!(formatted.contains("2 *\n"), "{formatted}");
        assert_eq!(format(&formatted).unwrap(), formatted);
    }

    #[test]
    fn parsed_value_boundaries_and_binary_grouping_survive_layout() {
        for (body, statements, tail) in [
            ("1\n(2)", 1, true),
            ("1;", 1, false),
            ("return\n1", 1, true),
        ] {
            let formatted = format(&format!("fn main()->i64{{{body}}}")).unwrap();
            let module = parser::parse(&formatted, 0).unwrap();
            let Decl::Function(function) = &module.declarations[0] else {
                panic!("function")
            };
            assert_eq!(function.body.statements.len(), statements);
            assert_eq!(function.body.tail.is_some(), tail);
            if body.starts_with("return") {
                assert!(
                    matches!(&function.body.statements[0].kind, StmtKind::Return(value) if matches!(value.kind, ExprKind::Unit))
                );
            }
        }
        let formatted = format("fn main()->bool{(1) | (2)==3}").unwrap();
        let module = parser::parse(&formatted, 0).unwrap();
        let Decl::Function(function) = &module.declarations[0] else {
            panic!("function")
        };
        let ExprKind::Binary(Binary::Eq, left, _) = &function.body.tail.as_ref().unwrap().kind
        else {
            panic!("outer comparison")
        };
        assert!(matches!(left.kind, ExprKind::Binary(Binary::BitOr, ..)));
        assert!(formatted.contains("((1) | (2)) == 3"));
    }
}
