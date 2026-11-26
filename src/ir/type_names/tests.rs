use super::*;
use crate::ir::origins::{Bounds, Owner};

#[test]
fn source_contract_names_are_alpha_normalized_and_round_trip() {
    for (source, expected) in [
        (
            "for[origin a] fnptr(ref[a] i64)->ref[a] i64",
            "for[origin call0] fnptr(ref[call0] i64) -> ref[call0] i64",
        ),
        (
            "for[origin renamed] fnptr(ref[renamed] i64)->ref[renamed] i64",
            "for[origin call0] fnptr(ref[call0] i64) -> ref[call0] i64",
        ),
        (
            "for[where T:Sized] fnptr()->bool",
            "for[where T: Sized] fnptr() -> bool",
        ),
        ("fnptr(T)->bool", "for[where T: Sized] fnptr(T) -> bool"),
        ("((i64,),(),(bool,i64))", "((i64,), void, (bool, i64))"),
        (
            "for[origin a,origin b] fnptr(mut[a] i64,mut[b] i64)->(mut[a] i64,mut[b] i64)",
            "for[origin call0, origin call1] fnptr(mut[call0] i64, mut[call1] i64) -> (mut[call0] i64, mut[call1] i64)",
        ),
        (
            "for[where T:Copy] fnptr(T)->bool",
            "for[where T: Copy] fnptr(T) -> bool",
        ),
        (
            "for[origin unused] fnptr()->bool",
            "for[origin call0] fnptr() -> bool",
        ),
        (
            "fnptr(ref[static] i64)->ref[static] i64",
            "fnptr(ref[static] i64) -> ref[static] i64",
        ),
        (
            "fnptr(fnptr(ref i64)->ref i64,fnptr(ref i64)->ref i64)->bool",
            "fnptr(for[origin call0] fnptr(ref[call0] i64) -> ref[call0] i64, for[origin call1] fnptr(ref[call1] i64) -> ref[call1] i64) -> bool",
        ),
        (
            "for[origin a,origin b where origin a:b] fnptr(ref[a] i64,ref[b] i64)->ref[b] i64",
            "for[origin call0, origin call1 where origin call0: call1] fnptr(ref[call0] i64, ref[call1] i64) -> ref[call1] i64",
        ),
        (
            "fnptr(ByteView,TextView)->bool",
            "for[origin call0, origin call1] fnptr(ByteView[origin call0], TextView[origin call1]) -> bool",
        ),
        (
            "fnptr(ref Row)->bool",
            "for[origin call0, origin call1 where origin call1: call0] fnptr(ref[call0] Row[origin call1]) -> bool",
        ),
        (
            "Result[List[fnptr(mut i64)->void],fnptr(ref i64)->i64]",
            "Result[List[for[origin call0] fnptr(mut[call0] i64) -> void], for[origin call1] fnptr(ref[call1] i64) -> i64]",
        ),
    ] {
        let declaration = |contract| {
            format!(
                "struct Row[origin data]{{key:ByteView[origin data]}}\nfn show[T](callback:{contract})->void{{}}"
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
    let program = crate::check_source("fn main()->i64{0}").unwrap();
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
        "for[origin call0] fnptr(fnptr(ByteView[origin call0]) -> bool, for[origin call1] fnptr(TextView[origin call1]) -> bool) -> ByteView[origin call0]"
    );
    assert_eq!(
        program.type_name(&Ty::ByteView(outer)),
        "ByteView[origin @0.0]"
    );
}

#[test]
fn fixed_origins_in_nested_domain_terms_are_reserved_before_binding() {
    let program = crate::check_source("fn scope[origin call0]()->void{}").unwrap();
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
        "for[origin call1 where origin call1: static, for[where List[TextView[origin call0]]: Copy] fnptr() -> bool: origin call1] fnptr() -> bool"
    );
}
