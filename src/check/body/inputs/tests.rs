use super::*;
use crate::{
    check::{Names, aliases::Aliases, body::Prepared},
    ir::{
        origins::{Bounds, Owner},
        parameters::Argument,
    },
};
use std::collections::BTreeMap;

#[test]
fn lending_candidate_queries_do_not_anchor_flexible_origins() {
    let source = "struct Item[origin a]{value:ref[a] i64}\nfn main()->i64{0}\nfn witness[origin a,origin b](left:ref[a] i64,right:ref[b] i64)->void{}";
    let program = crate::check_source(source).unwrap();
    let inputs = [crate::check::Input {
        name: "test".into(),
        syntax: crate::parser::parse(source, 0).unwrap(),
        imports: BTreeMap::new(),
        member_roots: Default::default(),
        standard: None,
    }];
    let names = Names {
        inputs: &inputs,
        module_owners: &[0],
        local_members: &[BTreeMap::new()],
        symbols: vec![BTreeMap::new()],
        aliases: Aliases::new(vec![]),
        methods: BTreeMap::new(),
        traits: Default::default(),
    };
    let crate::ast::Decl::Function(syntax) = &inputs[0].syntax.declarations[2] else {
        unreachable!()
    };
    let prepared = Prepared::resolve(&program, &names, 0, 1, syntax).unwrap();
    let mut warnings = Vec::new();
    let suppliers = crate::check::families::Suppliers::new(&program);
    let mut checker = FunctionChecker::new(&suppliers, &mut warnings, 1, prepared);
    let flexible = crate::ir::origins::Origin::inferred(1, syntax.span, 0);
    let ty = Ty::Record(0, vec![Argument::Origin(flexible)]);
    let revision = checker.inference.revision();
    for index in [0, 1] {
        let rigid = crate::ir::origins::Origin::Parameter {
            owner: Owner::Function(1),
            index,
        };
        let wanted = Ty::Record(0, vec![Argument::Origin(rigid)]);
        assert_eq!(
            checker.lending_paths(
                &ty,
                super::LendingTarget::Referent(&wanted),
                &Bounds::default()
            ),
            [(vec![], true)],
            "eligibility must not depend on which candidate was queried first"
        );
        assert_eq!(
            checker.inference.ty(&ty),
            ty,
            "potential suppliers do not impose application equality"
        );
        assert_eq!(checker.inference.revision(), revision);
    }
}
