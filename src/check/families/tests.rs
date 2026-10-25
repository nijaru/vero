use super::*;

#[test]
fn only_a_mandatory_sole_opaque_return_preserves_its_input() {
    let program = crate::check_source(
        r#"
fn same[T](value:T)->T{value}
fn borrowed[T](value:&mut T)->Unit{}
fn consume[T](value:T)->Unit{}
fn choose[T](first:T,second:T)->T{let _=second;first}
fn population[T](values:List[T])->List[T]{let _=values;list()}
fn optional[T](value:T)->Result[T,I64]{let _=value;Err(0)}
fn copied[T](value:T)->T where T:Copy{value}
fn reborrowed[T](value:T)->T{{let _=&value};value}
fn main()->I64{0}
"#,
    )
    .unwrap();
    let suppliers = Suppliers::new(&program);
    for (function, signature) in program.signatures.iter().enumerate() {
        assert_eq!(
            suppliers.preserves_input(function),
            matches!(signature.name.as_str(), "same" | "copied" | "reborrowed"),
            "{}",
            signature.name
        );
    }
}

#[test]
fn suppliers_follow_rigid_parameters_and_declared_copy_exposure() {
    let program = crate::check_source(
        r#"
fn inventory['a,T,U](
    _owned:T, _shared:&'a T, _exclusive:&'a mut T,
    _nested:&'a &'a mut T, _sum:Result[T,U], _many:List[T], _other:U
)->Unit {}
fn copy_inventory['a,T](_shared:&'a T, _nested:&'a &'a mut T)->Unit where T:Copy {}
fn vacant[T]()->Unit {}
fn main()->I64 {0}
"#,
    )
    .unwrap();
    let suppliers = Suppliers::new(&program);
    let parameter = |function, index| TypeParameter {
        owner: Owner::Function(function),
        index,
    };
    assert_eq!(
        suppliers.get(0, parameter(0, 1)),
        &[
            Incoming::new(4, vec![Component::Variant(1)]),
            Incoming::new(6, vec![]),
        ]
        .into(),
        "U remains distinct from the neighboring T occurrences"
    );
    assert_eq!(
        suppliers.get(0, parameter(0, 0)),
        &[
            Incoming::new(0, vec![]),
            Incoming::new(2, vec![]).contents(&[]),
            Incoming::new(4, vec![Component::Variant(0)]),
            Incoming::new(5, vec![Component::Element]),
        ]
        .into(),
        "shared exposure cannot supply a non-Copy T, including through nested references"
    );
    assert_eq!(
        suppliers.get(1, parameter(1, 0)),
        &[
            Incoming::new(0, vec![]).contents(&[]),
            Incoming::new(1, vec![]).contents(&[]).contents(&[]),
        ]
        .into(),
        "Copy permits shared exposure without dropping either descriptor layer"
    );
    assert!(suppliers.get(2, parameter(2, 0)).is_empty());
}
