use super::*;
use crate::ir::origins::{Bounds, Owner};

#[test]
fn source_contract_names_are_alpha_normalized_and_round_trip() {
    for (source, expected) in [
        (
            "for[origin a] fnptr(ref[a] I64)->ref[a] I64",
            "for[origin call0] fnptr(ref[call0] I64) -> ref[call0] I64",
        ),
        (
            "for[origin renamed] fnptr(ref[renamed] I64)->ref[renamed] I64",
            "for[origin call0] fnptr(ref[call0] I64) -> ref[call0] I64",
        ),
        (
            "for[where T:Sized] fnptr()->Bool",
            "for[where T: Sized] fnptr() -> Bool",
        ),
        ("fnptr(T)->Bool", "for[where T: Sized] fnptr(T) -> Bool"),
        ("((I64,),(),(Bool,I64))", "((I64,), void, (Bool, I64))"),
        (
            "for[origin a,origin b] fnptr(mut[a] I64,mut[b] I64)->(mut[a] I64,mut[b] I64)",
            "for[origin call0, origin call1] fnptr(mut[call0] I64, mut[call1] I64) -> (mut[call0] I64, mut[call1] I64)",
        ),
        (
            "for[where T:Copy] fnptr(T)->Bool",
            "for[where T: Copy] fnptr(T) -> Bool",
        ),
        (
            "for[origin unused] fnptr()->Bool",
            "for[origin call0] fnptr() -> Bool",
        ),
        (
            "fnptr(ref[static] I64)->ref[static] I64",
            "fnptr(ref[static] I64) -> ref[static] I64",
        ),
        (
            "fnptr(fnptr(ref I64)->ref I64,fnptr(ref I64)->ref I64)->Bool",
            "fnptr(for[origin call0] fnptr(ref[call0] I64) -> ref[call0] I64, for[origin call1] fnptr(ref[call1] I64) -> ref[call1] I64) -> Bool",
        ),
        (
            "for[origin a,origin b where 'a:'b] fnptr(ref[a] I64,ref[b] I64)->ref[b] I64",
            "for[origin call0, origin call1 where 'call0: 'call1] fnptr(ref[call0] I64, ref[call1] I64) -> ref[call1] I64",
        ),
        (
            "fnptr(ByteView,TextView)->Bool",
            "for[origin call0, origin call1] fnptr(ByteView['call0], TextView['call1]) -> Bool",
        ),
        (
            "fnptr(ref Row)->Bool",
            "for[origin call0, origin call1 where 'call1: 'call0] fnptr(ref[call0] Row['call1]) -> Bool",
        ),
        (
            "Result[List[fnptr(mut I64)->void],fnptr(ref I64)->I64]",
            "Result[List[for[origin call0] fnptr(mut[call0] I64) -> void], for[origin call1] fnptr(ref[call1] I64) -> I64]",
        ),
    ] {
        let declaration = |contract| {
            format!(
                "struct Row['data]{{key:ByteView['data]}}\nfn show[T](callback:{contract})->void{{}}"
            )
        };
        let program = crate::check_source(&declaration(source))
            .unwrap_or_else(|error| panic!("{source}\n{error:?}"));
        let ty = &program.signatures[0].params[0].ty;
        let name = program.type_name(ty);
        assert_eq!(name, expected, "{source}");
        let reparsed = crate::check_source(&declaration(&name))
            .unwrap_or_else(|error| panic!("{name}\n{error:?}"));
        assert_eq!(&reparsed.signatures[0].params[0].ty, ty);
    }
}

#[test]
fn empty_nested_scopes_do_not_rebind_outer_origins_or_leak_sibling_labels() {
    let program = crate::check_source("fn main()->I64{0}").unwrap();
    let outer = Origin::Bound { depth: 0, index: 0 };
    let through_empty = Ty::FunctionPointer(Box::new(PointerContract::closed(
        vec![Ty::ByteView(Origin::Bound { depth: 1, index: 0 })],
        Ty::Bool,
    )));
    let independent = Ty::FunctionPointer(Box::new(PointerContract {
        origin_count: 1,
        bounds: Bounds::default(),
        type_requirements: vec![],
        params: vec![Ty::TextView(outer)],
        result: Ty::Bool,
    }));
    // Display follows IR scope structure even where dependent nesting is not
    // yet admitted by the checker; it must not reinterpret the bound origins.
    let ty = Ty::FunctionPointer(Box::new(PointerContract {
        origin_count: 1,
        bounds: Bounds::default(),
        type_requirements: vec![],
        params: vec![through_empty, independent],
        result: Ty::ByteView(outer),
    }));
    assert_eq!(
        program.type_name(&ty),
        "for[origin call0] fnptr(fnptr(ByteView['call0]) -> Bool, for[origin call1] fnptr(TextView['call1]) -> Bool) -> ByteView['call0]"
    );
    assert_eq!(program.type_name(&Ty::ByteView(outer)), "ByteView['@0.0]");
}

#[test]
fn fixed_origins_in_nested_domain_terms_are_reserved_before_binding() {
    let program = crate::check_source("fn scope['call0]()->void{}").unwrap();
    let fixed = Origin::Parameter {
        owner: Owner::Function(0),
        index: 0,
    };
    let mut nested = PointerContract::closed(vec![], Ty::Bool);
    nested.type_requirements = vec![TypeRequirement::Copy(Ty::List(Box::new(Ty::TextView(
        fixed,
    ))))];
    let mut bounds = Bounds::default();
    bounds.require(Origin::Bound { depth: 0, index: 0 }, Origin::Static);
    let ty = Ty::FunctionPointer(Box::new(PointerContract {
        origin_count: 1,
        bounds,
        type_requirements: vec![TypeRequirement::Outlives {
            ty: Ty::FunctionPointer(Box::new(nested)),
            origin: Origin::Bound { depth: 0, index: 0 },
        }],
        params: vec![],
        result: Ty::Bool,
    }));
    assert_eq!(
        program.type_name(&ty),
        "for[origin call1 where 'call1: 'static, for[where List[TextView['call0]]: Copy] fnptr() -> Bool: 'call1] fnptr() -> Bool"
    );
}
