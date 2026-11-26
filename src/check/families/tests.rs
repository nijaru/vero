use super::*;

#[test]
fn closed_opaque_effects_follow_input_and_result_inventories() {
    let program = crate::check_source(
        r#"
struct Pair[T]{left:T,right:T}
struct Packet[T]{item:T,extra:List[T]}
enum Either[T]{Left(T),Right(T)}
enum Maybe[T]{Kept(T),Empty}
enum Three[T]{Kept(T),Empty,Other}
struct Borrowed[origin a,T]{value:T,slot:mut[a] i64}
struct Shell[T]{value:Result[T,i64]}
struct NominalShell[T]{value:Maybe[T]}
struct Metadata[T]{code:i64,value:Result[i64,T]}
struct Nested[T]{value:Shell[T]}
struct Hooked[T]{value:Result[T,i64]}
impl[T] Drop for Hooked[T]{fn drop(self:mut Hooked[T])->void{}}
struct Sibling[T,U]{value:Result[T,i64],other:U}
enum Unavailable{Empty}
struct AffineAlternate[T]{value:Result[T,Unavailable]}
fn shell[T](value:T)->Shell[T]{Shell{value:Ok(value)}}
fn shell_nominal[T](value:T)->NominalShell[T]{NominalShell{value:Maybe.Kept(value)}}
fn shell_controls[T](_flag:bool,value:T)->Metadata[T]{Metadata{code:7,value:Err(value)}}
fn shell_copy[T](value:T)->Shell[T] where T:Copy{Shell{value:Ok(value)}}
fn shell_nested[T](value:T)->Nested[T]{Nested{value:Shell{value:Ok(value)}}}
fn shell_hook[T](value:T)->Hooked[T]{Hooked{value:Ok(value)}}
fn shell_reference[origin a,T](value:T,other:ref[a] i64)->Sibling[T,ref[a] i64]{Sibling{value:Ok(value),other}}
fn shell_owner[T](value:T,other:Bytes)->Sibling[T,Bytes]{Sibling{value:Ok(value),other}}
fn shell_two_inputs[T](left:T,right:T)->Shell[T]{let _=right;Shell{value:Ok(left)}}
fn shell_optional_input[T](value:Result[T,i64])->Shell[T]{Shell{value}}
fn shell_two_fields[T](value:T)->Sibling[T,Result[T,i64]]{Sibling{value:Ok(value),other:Err(0)}}
fn shell_borrowed_control[T](value:T,_slot:mut i64)->Shell[T]{Shell{value:Ok(value)}}
fn shell_affine_alternate[T](value:T)->AffineAlternate[T]{AffineAlternate{value:Ok(value)}}
fn affine_optional[T](value:T)->Result[T,Unavailable]{Ok(value)}
fn affine_choice[T](left:T,right:T)->Result[T,Unavailable]{let _=right;Ok(left)}
fn affine_inputs[T](left:Result[T,Unavailable],right:Result[T,Unavailable])->Result[T,Unavailable]{left}
fn affine_slot[T](slot:mut Result[T,Unavailable])->void{deref slot=Err(Unavailable.Empty)}
fn hooked_alternate[T](value:T)->Result[T,Hooked[i64]]{Ok(value)}
fn hooked_inputs[T](left:Result[T,Hooked[i64]],right:Result[T,Hooked[i64]])->Result[T,Hooked[i64]]{left}
fn hooked_slot[T](slot:mut Result[T,Hooked[i64]])->void{}
fn same[T](value:T)->T{value}
fn pair[T](first:T,second:T)->Pair[T]{Pair{left:second,right:first}}
fn unpack[T](values:Pair[T])->Pair[T]{values}
fn either[T](value:Either[T])->Either[T]{value}
fn optional_input[T](value:Result[T,i64])->T{match value{Ok(item)=>{item},Err(_)=>{loop{}}}}
fn with_list[T](value:T)->Packet[T]{Packet{item:value,extra:List[_].new()}}
fn tagged[T](value:T,_flag:bool)->T{value}
fn extra_population[T,U](a:T,b:T,_extra:List[U])->Pair[T]{Pair{left:a,right:b}}
fn extra_optional[T,U](a:T,b:T,_extra:Result[U,i64])->Pair[T]{Pair{left:a,right:b}}
fn extra_slot[T,U](a:T,b:T,_extra:mut List[U])->Pair[T]{Pair{left:a,right:b}}
fn same_population[T](a:T,b:T,_extra:List[T])->Pair[T]{Pair{left:a,right:b}}
fn copy_deficit[T,U](value:T,_discarded:U)->T where U:Copy{value}
fn copy_population[T](values:List[T])->void where T:Copy{let _=values}
fn other_family[T,U](value:T,_discarded:U)->T{value}
fn known_reference[T](value:T,_slot:mut i64)->T{value}
fn nested_reference[origin a,T](value:Borrowed[origin a,T])->Borrowed[origin a,T]{value}
fn error_result[T](first:T,second:T)->Result[Pair[T],i64]{let _=first;let _=second;Err(9)}
fn borrowed[T](value:mut T)->void{}
fn exchange[T](slot:mut T,value:T)->T{replace(slot,value)}
fn swap_slots[T:Sized](first:mut T,second:mut T)->void{swap(first,second)}
fn discard_extra[T](slot:mut T,value:T)->void{let _=value}
fn clear_slot[T](slot:mut Result[T,i64])->void{deref slot=Err(0)}
fn slot_controls[T](_flag:bool,slot:mut Result[i64,T],_code:i64)->void{}
fn nominal_slot[T](slot:mut Maybe[T])->void{}
fn copy_slot[T](slot:mut Result[T,i64])->void where T:Copy{}
fn two_slots[T](left:mut Result[T,i64],right:mut Result[T,i64])->void{}
fn slot_owner[T](slot:mut Result[T,i64],value:T)->void{}
fn slot_bytes[T](slot:mut Result[T,i64],value:Bytes)->void{}
fn slot_reference[T](slot:mut Result[T,i64],other:mut i64)->void{}
fn slot_result[T](slot:mut Result[T,i64])->bool{true}
fn slot_three[T](slot:mut Three[T])->void{}
fn slot_nested[T](slot:mut Result[Pair[T],i64])->void{}
fn slot_alternate_owner[T](slot:mut Result[T,Bytes])->void{}
fn slot_alternate_reference[origin a,T](slot:mut Result[T,ref[a] i64])->void{}
fn take_slot[T](slot:mut Result[T,i64])->T{
    match replace(slot,Err(0)){Ok(item)=>{item},Err(_)=>{loop{}}}
}
fn other_slot_family[T,U](slot:mut T,other:U)->void{let _=other}
fn nested_slot[T](slot:mut mut T)->void{}
fn consume[T](value:T)->void{}
fn consume_population[T](values:List[T])->void{}
fn consume_populations[T](left:List[T],right:List[T])->void{}
fn borrowed_population[T](values:mut List[T])->void{}
fn consume_two[T](first:T,second:T)->void{}
fn consume_pair[T](values:Pair[T])->void{}
fn consume_optional[T](value:Result[T,i64])->bool{true}
fn consume_with_copy[T,U](value:T,other:U)->U where U:Copy{other}
fn choose[T](first:T,second:T)->T{let _=second;first}
fn choice_controls[T](_flag:bool,first:T,_offset:i64,second:T)->T{second}
fn choice_reference[T](first:T,second:T,_slot:mut i64)->T{first}
fn choice_owner[T](first:T,second:T,_bytes:Bytes)->T{second}
fn population[T](values:List[T])->List[T]{let _=values;List[_].new()}
fn optional[T](value:T)->Result[T,i64]{let _=value;Err(0)}
fn optional_controls[T](_flag:bool,value:T,_offset:i64)->Result[i64,T]{Err(value)}
fn nominal_optional[T](value:T)->Maybe[T]{Maybe.Kept(value)}
fn optional_choice[T](left:T,right:T)->Result[T,i64]{let _=right;Ok(left)}
fn nominal_optional_choice[T](left:T,right:T)->Maybe[T]{let _=left;Maybe.Kept(right)}
fn optional_choice_controls[T](_flag:bool,left:T,_code:i64,right:T)->Result[i64,T]{let _=right;Err(left)}
fn optional_choice_copy[T](left:T,right:T)->Result[T,i64] where T:Copy{let _=right;Ok(left)}
fn optional_inputs[T](left:Result[T,i64],right:Result[T,i64])->Result[T,i64]{left}
fn nominal_optional_inputs[T](left:Maybe[T],right:Maybe[T])->Maybe[T]{right}
fn optional_inputs_controls[T](_flag:bool,left:Result[i64,T],_code:i64,right:Result[i64,T])->Result[i64,T]{left}
fn optional_inputs_copy[T](left:Result[T,i64],right:Result[T,i64])->Result[T,i64] where T:Copy{right}
fn optional_single_input[T](value:Result[T,i64])->Result[T,i64]{value}
fn optional_three_sums[T](left:Result[T,i64],middle:Result[T,i64],right:Result[T,i64])->Result[T,i64]{left}
fn optional_inputs_reference[T](left:Result[T,i64],right:Result[T,i64],_slot:mut i64)->Result[T,i64]{left}
fn optional_inputs_owner[T](left:Result[T,i64],right:Result[T,i64],_bytes:Bytes)->Result[T,i64]{right}
fn optional_inputs_extra[T](left:Result[T,i64],right:Result[T,i64],_value:T)->Result[T,i64]{left}
fn optional_inputs_mixed[T](left:Result[T,bool],right:Result[T,i64])->Result[T,i64]{right}
fn optional_inputs_nested[T](left:Maybe[Pair[T]],right:Maybe[Pair[T]])->Maybe[Pair[T]]{left}
fn optional_inputs_alternate_owner[T](left:Result[T,Bytes],right:Result[T,Bytes])->Result[T,Bytes]{right}
fn optional_inputs_alternate_reference[T](left:Result[T,ref[static] i64],right:Result[T,ref[static] i64])->Result[T,ref[static] i64]{left}
fn optional_inputs_three_variants[T](left:Three[T],right:Three[T])->Three[T]{right}
fn optional_three_inputs[T](first:T,second:T,third:T)->Result[T,i64]{let _=second;let _=third;Ok(first)}
fn optional_choice_reference[T](left:T,right:T,_slot:mut i64)->Result[T,i64]{let _=right;Ok(left)}
fn optional_choice_owner[T](left:T,right:T,_bytes:Bytes)->Result[T,i64]{let _=right;Ok(left)}
fn optional_choice_nested[T](left:T,right:T)->Maybe[Pair[T]]{Maybe.Kept(Pair{left:left,right:right})}
fn optional_choice_other_family[T,U](left:T,right:T,_other:U)->Result[T,i64]{let _=right;Ok(left)}
fn optional_choice_alternate_reference[T](left:T,right:T)->Result[T,ref[static] i64]{let _=right;Ok(left)}
fn optional_choice_three_variants[T](left:T,right:T)->Three[T]{let _=right;Three.Kept(left)}
fn optional_reference[T](value:T,_slot:mut i64)->Result[T,i64]{Ok(value)}
fn optional_owner[T](value:T)->Result[T,Bytes]{let _=value;Err(Bytes.new())}
fn optional_copy[T](value:T)->Result[T,i64] where T:Copy{Ok(value)}
fn copied[T](value:T)->T where T:Copy{value}
fn reborrowed[T](value:T)->T{{let _=ref value};value}
fn main()->i64{0}
"#,
    )
    .unwrap();
    let suppliers = Suppliers::new(&program);
    for (function, signature) in program.signatures.iter().enumerate() {
        if program.functions[function].body.span.source != 0 {
            continue; // This inventory describes declarations in the fixture, not the embedded stdlib.
        }
        assert_eq!(
            suppliers.opaque_effects(function),
            if matches!(
                signature.name.as_str(),
                "same"
                    | "pair"
                    | "unpack"
                    | "with_list"
                    | "either"
                    | "optional_input"
                    | "unwrap"
                    | "optional_copy"
                    | "shell_copy"
                    | "optional_choice_copy"
                    | "optional_inputs_copy"
                    | "copy_slot"
                    | "tagged"
                    | "copy_deficit"
                    | "copy_population"
                    | "copied"
                    | "reborrowed"
                    | "known_reference"
                    | "borrowed"
                    | "exchange"
                    | "swap_slots"
                    | "take_slot"
            ) {
                OpaqueEffects::Preserved
            } else if matches!(
                signature.name.as_str(),
                "consume"
                    | "consume_population"
                    | "consume_populations"
                    | "consume_two"
                    | "consume_pair"
                    | "consume_optional"
                    | "consume_with_copy"
            ) {
                OpaqueEffects::Consumed
            } else if signature.name == "choose" {
                OpaqueEffects::Finite(FiniteEffects::Choice([0, 1]))
            } else if signature.name == "choice_controls" {
                OpaqueEffects::Finite(FiniteEffects::Choice([1, 3]))
            } else if matches!(
                signature.name.as_str(),
                "shell" | "shell_nominal" | "shell_affine_alternate"
            ) {
                OpaqueEffects::Finite(FiniteEffects::Optional {
                    inputs: [Some(0), None],
                    result_path: vec![Component::Field(0)],
                    retained: 0,
                    discarded: 1,
                })
            } else if signature.name == "shell_nested" {
                OpaqueEffects::Finite(FiniteEffects::Optional {
                    inputs: [Some(0), None],
                    result_path: vec![Component::Field(0), Component::Field(0)],
                    retained: 0,
                    discarded: 1,
                })
            } else if signature.name == "shell_controls" {
                OpaqueEffects::Finite(FiniteEffects::Optional {
                    inputs: [Some(1), None],
                    result_path: vec![Component::Field(1)],
                    retained: 1,
                    discarded: 0,
                })
            } else if matches!(
                signature.name.as_str(),
                "optional" | "nominal_optional" | "affine_optional"
            ) {
                OpaqueEffects::Finite(FiniteEffects::Optional {
                    inputs: [Some(0), None],
                    result_path: vec![],
                    retained: 0,
                    discarded: 1,
                })
            } else if matches!(
                signature.name.as_str(),
                "optional_choice"
                    | "nominal_optional_choice"
                    | "optional_inputs"
                    | "nominal_optional_inputs"
                    | "affine_choice"
                    | "affine_inputs"
            ) {
                OpaqueEffects::Finite(FiniteEffects::Optional {
                    inputs: [Some(0), Some(1)],
                    result_path: vec![],
                    retained: 0,
                    discarded: 1,
                })
            } else if matches!(
                signature.name.as_str(),
                "optional_choice_controls" | "optional_inputs_controls"
            ) {
                OpaqueEffects::Finite(FiniteEffects::Optional {
                    inputs: [Some(1), Some(3)],
                    result_path: vec![],
                    retained: 1,
                    discarded: 0,
                })
            } else if matches!(
                signature.name.as_str(),
                "clear_slot" | "nominal_slot" | "affine_slot"
            ) {
                OpaqueEffects::Finite(FiniteEffects::OptionalSlot {
                    input: 0,
                    discarded: 1,
                })
            } else if signature.name == "slot_controls" {
                OpaqueEffects::Finite(FiniteEffects::OptionalSlot {
                    input: 1,
                    discarded: 0,
                })
            } else if signature.name == "optional_controls" {
                OpaqueEffects::Finite(FiniteEffects::Optional {
                    inputs: [Some(1), None],
                    result_path: vec![],
                    retained: 1,
                    discarded: 0,
                })
            } else if matches!(
                signature.name.as_str(),
                "shell_two_inputs"
                    | "shell_borrowed_control"
                    | "nested_reference"
                    | "choice_reference"
                    | "optional_inputs_reference"
                    | "optional_choice_reference"
                    | "optional_reference"
                    | "shell_reference"
                    | "optional_inputs_alternate_reference"
                    | "optional_choice_alternate_reference"
                    | "shell_optional_input"
                    | "shell_two_fields"
                    | "other_family"
                    | "error_result"
                    | "optional_single_input"
                    | "optional_inputs_mixed"
                    | "optional_inputs_three_variants"
                    | "optional_choice_nested"
                    | "optional_choice_three_variants"
                    | "ok_or"
                    | "optional_three_inputs"
            ) {
                OpaqueEffects::Finite(FiniteEffects::Owned)
            } else {
                OpaqueEffects::General
            },
            "{}",
            signature.name
        );
        assert_eq!(
            !suppliers.transports(function).is_empty(),
            matches!(
                signature.name.as_str(),
                "same"
                    | "pair"
                    | "unpack"
                    | "tagged"
                    | "copy_deficit"
                    | "other_family"
                    | "extra_population"
                    | "extra_optional"
                    | "extra_slot"
                    | "nested_reference"
                    | "known_reference"
                    | "borrowed"
                    | "exchange"
                    | "swap_slots"
                    | "other_slot_family"
                    | "reborrowed"
            ),
            "fixed affine transport ports: {}",
            signature.name
        );
        if matches!(
            signature.name.as_str(),
            "extra_population" | "extra_optional" | "extra_slot"
        ) {
            let plans = suppliers.transports(function);
            assert_eq!(plans.len(), 1, "only rigid T has a fixed inventory");
            assert_eq!(plans[0].parameter.index, 0);
        }
        for transport in suppliers.transports(function) {
            assert_eq!(transport.inputs.len(), transport.outputs.len());
            assert!(!program.copyable(&Ty::Parameter(transport.parameter)));
        }
    }
}

#[test]
fn metadata_ports_separate_borrowed_hooks_from_owning_and_extractive_routes() {
    let program = crate::check_source(
        r#"
struct Decision{allow:bool}
struct Control[origin a]{value:mut[a] Decision}
struct View[origin a]{allow:ref[a] bool}
struct Message[origin a]{data:ByteView[origin a]}
struct Indirect[origin a,origin b]{data:Result[ref[a] Message[origin b],i64]}
struct Writer[origin a]{data:mut[a] bool}
struct Resource[origin a]{data:ref[a] Bytes}
struct Owner[origin a,T]{data:ref[a] T}
struct Hooked{code:i64}
impl Drop for Hooked{fn drop(self:mut Hooked)->void{}}
struct HookView[origin a]{data:ref[a] Hooked}
struct HookWriter[origin a]{data:mut[a] bool}
impl[origin a] Drop for HookWriter[origin a]{fn drop(self:mut HookWriter[origin a])->void{}}
struct HookOwner[T]{data:T}
impl[T] Drop for HookOwner[T]{fn drop(self:mut HookOwner[T])->void{}}
fn owned_hook[T](_control:Hooked,first:T,second:T)->T{let _=second;first}
fn owned_hook_shell[T](_control:Result[Hooked,i64],first:T,second:T)->T{let _=second;first}
fn shared_hook[T](_control:ref Hooked,first:T,second:T)->T{let _=second;first}
fn shared_hook_shell[origin a,T](_control:HookView[origin a],first:T,second:T)->T{let _=second;first}
fn hooked_writer[origin a,T](_control:mut HookWriter[origin a],first:T,second:T)->T{let _=second;first}
fn hooked_owner[T](_control:mut HookOwner[T],first:T,second:T)->T{let _=second;first}
fn hooked_resource[T](_control:mut HookOwner[Bytes],first:T,second:T)->T{let _=second;first}
fn known_only[T](view:ByteView)->ByteView{view}
fn byte_view[origin a,T](view:ByteView[origin a],first:T,second:T)->Result[T,ByteView[origin a]]{let _=first;let _=second;Err(view)}
fn text_view[origin a,T](view:TextView[origin a],first:T,second:T)->Result[T,TextView[origin a]]{let _=first;let _=second;Err(view)}
fn message_record[origin a,T](view:Message[origin a],first:T,second:T)->Result[T,Message[origin a]]{let _=first;let _=second;Err(view)}
fn scalar[T](first:T,_control:ref bool,second:T)->T{let _=second;first}
fn affine_record[T](_control:ref Decision,first:T,second:T)->Result[T,i64]{let _=second;Ok(first)}
fn discard[T](_control:ref Decision,first:T,second:T)->void{}
fn mutable[T](_control:mut bool,first:T,second:T)->T{let _=second;first}
fn mutable_affine[T](_control:mut Decision,first:T,second:T)->T{let _=second;first}
fn mutable_shell[origin a,T](_control:Control[origin a],first:T,second:T)->T{let _=second;first}
fn known_mutable(_control:mut Decision)->void{}
fn writable_view[origin a,T](_control:mut View[origin a],first:T,second:T)->T{let _=second;first}
fn writable_message[origin a,T](_control:mut Message[origin a],first:T,second:T)->T{let _=second;first}
fn writable_writer[origin a,T](_control:mut Writer[origin a],first:T,second:T)->T{let _=second;first}
fn writable_owner[T](_control:mut T,first:T,second:T)->T{let _=second;first}
fn writable_resource[T](_control:mut Bytes,first:T,second:T)->T{let _=second;first}
fn writable_hook[T](_control:mut Hooked,first:T,second:T)->T{let _=second;first}
fn observed_owner[T](_control:ref T,first:T,second:T)->T{let _=second;first}
fn referenced_data[origin a,T](_control:ref View[origin a],first:T,second:T)->T{let _=second;first}
fn referenced_message[origin a,T](_control:ref Message[origin a],first:T,second:T)->T{let _=second;first}
fn indirect_message[origin a,origin b,T](_control:ref Indirect[origin a,origin b],first:T,second:T)->T{let _=second;first}
fn nested_mutable[origin a,T](_control:ref Writer[origin a],first:T,second:T)->T{let _=second;first}
fn nested_resource[origin a,T](_control:ref Resource[origin a],first:T,second:T)->T{let _=second;first}
fn nested_owner[origin a,T](_control:ref Owner[origin a,T],first:T,second:T)->T{let _=second;first}
fn nested_hook[origin a,T](_control:ref HookView[origin a],first:T,second:T)->T{let _=second;first}
fn returned_control[origin a,T](control:ref[a] bool,first:T,second:T)->Result[T,ref[a] bool]{let _=first;let _=second;Err(control)}
fn main()->i64{0}
"#,
    )
    .unwrap();
    let suppliers = Suppliers::new(&program);
    for (function, signature) in program.signatures.iter().enumerate() {
        if program.functions[function].body.span.source != 0 {
            continue; // This inventory describes declarations in the fixture, not the embedded stdlib.
        }
        let expected = if matches!(
            signature.name.as_str(),
            "scalar"
                | "mutable"
                | "mutable_affine"
                | "mutable_shell"
                | "writable_view"
                | "writable_message"
                | "writable_hook"
                | "shared_hook"
                | "shared_hook_shell"
                | "nested_hook"
                | "affine_record"
                | "discard"
                | "returned_control"
                | "byte_view"
                | "text_view"
                | "message_record"
                | "referenced_data"
                | "referenced_message"
                | "indirect_message"
                | "ok_or"
        ) {
            OpaqueEffects::Finite(FiniteEffects::Owned)
        } else if signature.name == "unwrap" {
            OpaqueEffects::Preserved
        } else if signature.name == "drop" && !signature.parameters.types.is_empty() {
            // HookOwner's borrowed Self must retain its only unsupplied T slot.
            OpaqueEffects::Preserved
        } else {
            OpaqueEffects::General
        };
        assert_eq!(
            suppliers.opaque_effects(function),
            expected,
            "{}",
            signature.name
        );
    }
}

#[test]
fn inventories_follow_the_supplied_contract_not_a_registered_declaration() {
    let program = crate::check_source("fn identity[T](value:T)->T{value}").unwrap();
    let mut contract = program.signatures[0].clone();
    assert_eq!(
        inventory::opaque_effects(&program, &contract),
        OpaqueEffects::Preserved
    );
    assert_eq!(inventory::transports(&program, &contract).len(), 1);

    let mut second = contract.params[0].clone();
    second.name = "other".into();
    contract.params.push(second);
    assert_eq!(
        inventory::opaque_effects(&program, &contract),
        OpaqueEffects::Finite(FiniteEffects::Choice([0, 1])),
    );
    assert!(inventory::transports(&program, &contract).is_empty());

    contract.result = Ty::Unit;
    assert_eq!(
        inventory::opaque_effects(&program, &contract),
        OpaqueEffects::Consumed
    );
    assert!(inventory::transports(&program, &contract).is_empty());
}

#[test]
fn callback_producer_disqualifies_inventory_based_owner_transport() {
    let program =
        crate::check_source("fn relay[T](item:T,_callback:fnptr(T)->void)->T{item}").unwrap();
    let mut signature = program.signatures[0].clone();
    let item = signature.params[0].ty.clone();
    assert_eq!(
        inventory::opaque_effects(&program, &signature),
        OpaqueEffects::Preserved
    );
    assert_eq!(inventory::transports(&program, &signature).len(), 1);

    // Construct the candidate interface directly: source admission must
    // continue rejecting this shape until its invocation is modeled.
    let Ty::FunctionPointer(mut callback) = signature.params[1].ty.clone() else {
        panic!("policy pointer");
    };
    callback.result = Ty::Result(Box::new(Ty::Unit), Box::new(item));
    signature.params[1].ty = Ty::Tuple(vec![Ty::Bool, Ty::FunctionPointer(callback)]);
    assert_eq!(
        inventory::opaque_effects(&program, &signature),
        OpaqueEffects::General
    );
    assert!(inventory::transports(&program, &signature).is_empty());
}

#[test]
fn suppliers_follow_rigid_parameters_and_declared_copy_exposure() {
    let program = crate::check_source(
        r#"
fn inventory[origin a,T,U](
    _owned:T, _shared:ref[a] T, _exclusive:mut[a] T,
    _nested:ref[a] mut[a] T, _sum:Result[T,U], _many:List[T], _other:U
)->void {}
fn copy_inventory[origin a,T](_shared:ref[a] T, _nested:ref[a] mut[a] T)->void where T:Copy {}
fn vacant[T]()->void {}
fn main()->i64 {0}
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
