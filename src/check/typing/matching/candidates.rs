//! Enumerate choices in the original pattern tree, never synthetic executable ASTs.
use super::Budget;
use crate::{
    ast,
    source::{Result, Span},
};
use std::collections::BTreeMap;

pub(super) type Selection = BTreeMap<Span, usize>;

pub(super) fn first_structural(pattern: &ast::Pattern) -> Option<&ast::Pattern> {
    match &pattern.kind {
        ast::PatternKind::Alternatives(alternatives) => {
            alternatives.iter().find_map(first_structural)
        }
        ast::PatternKind::Binding { .. } | ast::PatternKind::Wildcard => None,
        _ => Some(pattern),
    }
}

pub(super) fn first_independent_shape(pattern: &ast::Pattern) -> Option<&ast::Pattern> {
    match &pattern.kind {
        ast::PatternKind::Alternatives(alternatives) => {
            alternatives.iter().find_map(first_independent_shape)
        }
        ast::PatternKind::Constructor {
            path: ast::ConstructorPath::Contextual(_),
            ..
        }
        | ast::PatternKind::Binding { .. }
        | ast::PatternKind::Wildcard => None,
        ast::PatternKind::Record(record)
            if matches!(record.path.kind, ast::ExprKind::ContextualCase(_)) =>
        {
            None
        }
        _ => Some(pattern),
    }
}

pub(super) fn selected<'a>(mut pattern: &'a ast::Pattern, choices: &Selection) -> &'a ast::Pattern {
    while let ast::PatternKind::Alternatives(alternatives) = &pattern.kind {
        pattern = &alternatives[choices[&pattern.span]];
    }
    pattern
}

pub(super) fn selections(pattern: &ast::Pattern, budget: &mut Budget) -> Result<Vec<Selection>> {
    enumerate(pattern.span, budget, |choices, encountered, budget| {
        visit_root(pattern, choices, encountered, budget)
    })
}

pub(in crate::check::typing) fn declaration_selections(
    pattern: &ast::BindingPattern,
    budget: &mut Budget,
) -> Result<Vec<Selection>> {
    enumerate(pattern.span, budget, |choices, encountered, budget| {
        visit(pattern, choices, encountered, budget)
    })
}

fn enumerate(
    span: Span,
    budget: &mut Budget,
    mut visit: impl FnMut(&Selection, &mut Encountered, &mut Budget) -> Result<()>,
) -> Result<Vec<Selection>> {
    let mut choices = Selection::new();
    let mut result = Vec::new();
    loop {
        let mut encountered = Vec::new();
        visit(&choices, &mut encountered, budget)?;
        budget.charge(encountered.len() + 1, span)?;
        result.push(
            encountered
                .iter()
                .map(|&(span, _, index)| (span, index))
                .collect(),
        );
        // Only selected branches participate. Inactive nested alternatives do
        // not multiply candidates. Later written choices are the fast digits.
        let Some(last) = encountered
            .iter()
            .rposition(|&(_, count, index)| index + 1 < count)
        else {
            break;
        };
        choices = encountered[..=last]
            .iter()
            .enumerate()
            .map(|(position, &(span, _, index))| (span, index + usize::from(position == last)))
            .collect();
    }
    Ok(result)
}

type Encountered = Vec<(Span, usize, usize)>;
fn choose(span: Span, count: usize, choices: &Selection, encountered: &mut Encountered) -> usize {
    let index = choices.get(&span).copied().unwrap_or(0);
    encountered.push((span, count, index));
    index
}
fn visit_root(
    pattern: &ast::Pattern,
    choices: &Selection,
    encountered: &mut Encountered,
    budget: &mut Budget,
) -> Result<()> {
    budget.charge(1, pattern.span)?;
    match &pattern.kind {
        ast::PatternKind::Alternatives(alternatives) => {
            let index = choose(pattern.span, alternatives.len(), choices, encountered);
            visit_root(&alternatives[index], choices, encountered, budget)?;
        }
        ast::PatternKind::Constructor {
            payload: Some(payload),
            ..
        } => visit(payload, choices, encountered, budget)?,
        ast::PatternKind::Tuple(items) => {
            for item in items {
                visit(item, choices, encountered, budget)?;
            }
        }
        ast::PatternKind::Record(record) => visit_record(record, choices, encountered, budget)?,
        _ => {}
    }
    Ok(())
}
fn visit(
    pattern: &ast::BindingPattern,
    choices: &Selection,
    encountered: &mut Encountered,
    budget: &mut Budget,
) -> Result<()> {
    budget.charge(1, pattern.span)?;
    match &pattern.kind {
        ast::BindingPatternKind::Alternatives(alternatives) => {
            let index = choose(pattern.span, alternatives.len(), choices, encountered);
            visit(&alternatives[index], choices, encountered, budget)?;
        }
        ast::BindingPatternKind::Constructor {
            payload: Some(payload),
            ..
        } => visit(payload, choices, encountered, budget)?,
        ast::BindingPatternKind::Tuple(items) => {
            for item in items {
                visit(item, choices, encountered, budget)?;
            }
        }
        ast::BindingPatternKind::Record(record) => {
            visit_record(record, choices, encountered, budget)?
        }
        _ => {}
    }
    Ok(())
}
fn visit_record(
    record: &ast::RecordPattern,
    choices: &Selection,
    encountered: &mut Encountered,
    budget: &mut Budget,
) -> Result<()> {
    for field in &record.fields {
        if let ast::RecordPatternField::Field { pattern, .. } = field {
            visit(pattern, choices, encountered, budget)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pattern(source: &str) -> ast::Pattern {
        let module = crate::parser::parse(source, 0).unwrap();
        let ast::Decl::Function(function) = module.declarations.into_iter().next().unwrap() else {
            panic!()
        };
        let ast::ExprKind::Match { mut arms, .. } = function.body.tail.unwrap().kind else {
            panic!()
        };
        arms.remove(0).pattern
    }

    #[test]
    fn earlier_choices_vary_slower_and_inactive_branches_do_not_multiply() {
        let pattern = pattern("fn f(v:R)->i64{match v{R{a:(true|false),b:(true|false)}=>{0}}}");
        let ast::PatternKind::Record(record) = &pattern.kind else {
            panic!()
        };
        let sites = record
            .fields
            .iter()
            .map(|field| {
                let ast::RecordPatternField::Field { pattern, .. } = field else {
                    panic!()
                };
                pattern.span
            })
            .collect::<Vec<_>>();
        let choices = selections(&pattern, &mut Budget::new()).unwrap();
        assert_eq!(
            choices
                .iter()
                .map(|choice| (choice[&sites[0]], choice[&sites[1]]))
                .collect::<Vec<_>>(),
            vec![(0, 0), (0, 1), (1, 0), (1, 1)]
        );
        let nested = self::pattern("fn f(v:bool)->i64{match v{true|(true|false)=>{0}}}");
        let choices = selections(&nested, &mut Budget::new()).unwrap();
        assert_eq!(choices.len(), 3);
        assert_eq!(
            choices.iter().map(BTreeMap::len).collect::<Vec<_>>(),
            vec![1, 2, 2]
        );
    }
}
