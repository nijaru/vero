mod support;

use std::process::Command;
use support::{Directory, expect};

const TYPES: &str = r#"
enum Pick['data]{Empty,Full(&'data mut I64)}
fn read['data](value:Pick['data])->I64{match value{Pick.Empty=>{0},Pick.Full(p)=>{*p}}}
fn inspect['slot,'data](value:&'slot Pick['data])->I64{match value{Pick.Empty=>{0},Pick.Full(p)=>{**p}}}
fn child['slot,'data](value:&'slot mut Pick['data])->Pick['slot]{match &mut *value{Pick.Empty=>{Pick.Empty},Pick.Full(p)=>{Pick.Full(&mut **p)}}}
fn install['slot,'data](value:&'slot mut Pick['data],parent:&'data mut I64)->Pick['slot]{let old=replace(&mut *value,Pick.Full(move parent));let _=move old;child(move value)}
fn rebind['slot,'data](var original:&'slot mut Pick['data],other:&'slot mut Pick['data])->Pick['slot]{original=move other;child(move original)}
fn result_child['slot,'data](value:&'slot mut Result[&'data mut I64,IoError])->Pick['slot]{match &mut *value{Ok(p)=>{Pick.Full(&mut **p)},Err(_)=>{Pick.Empty}}}
enum Pointer['slot,'data]{Empty,Full(&'slot mut Pick['data])}
fn deep['slot,'data](value:Pointer['slot,'data])->Pick['slot]{match value{Pointer.Empty=>{Pick.Empty},Pointer.Full(p)=>{child(move p)}}}
fn touch['outer,'slot,'data](value:&'outer mut Pointer['slot,'data])->Unit{}
struct Picks['data]{original:Pick['data],selected:Pick['data]}
fn rebind_owned['data](var original:Pick['data],other:Pick['data])->Picks['data]{let previous=replace(&mut original,move other);Picks{original:move previous,selected:move original}}
fn increment_choice['data](var left:Pick['data],var right:Pick['data],first:Bool)->Picks['data]{let selected=if first{&mut left}else{&mut right};match &mut *selected{Pick.Empty=>{},Pick.Full(p)=>{**p=**p+1}};Picks{original:move left,selected:move right}}
"#;

#[test]
fn referenced_payloads_preserve_original_slots_and_displaced_children() {
    for body in [
        "var empty:Pick['static]=Pick.Empty;read(child(&mut empty))+inspect(&empty)",
        "var n=7;var value=Pick.Full(&mut n);let selected=child(&mut value);let _=read(move selected);inspect(&value)",
        "var n=7;var value:Pick=Pick.Empty;let selected=install(&mut value,&mut n);let _=read(move selected);inspect(&value)",
        "var n=7;var value=Pick.Full(&mut n);var old=replace(&mut value,Pick.Empty);let selected=child(&mut old);inspect(&value)+read(move selected)",
        "var n=1;var m=2;let left=Pick.Full(&mut n);let right=Pick.Full(&mut m);var Picks{original:left,selected:right}=rebind_owned(move left,move right);let selected=child(&mut right);let independent=inspect(&left);independent+read(move selected)",
        "var n=7;var value:Result[&mut I64,IoError]=Ok(&mut n);read(result_child(&mut value))",
        "var empty:Pick['static]=Pick.Empty;read(deep(Pointer.Full(&mut empty)))",
        "var n=7;var value=Pick.Full(&mut n);read(deep(Pointer.Full(&mut value)))",
    ] {
        vero::check_source(&format!("{TYPES}\nfn main()->I64{{{body}}}")).unwrap();
    }
    for body in [
        "var n=7;var value=Pick.Full(&mut n);let selected=child(&mut value);let parent=inspect(&value);parent+read(move selected)",
        "var n=7;var value=Pick.Full(&mut n);let selected=child(&mut value);let old=replace(&mut value,Pick.Empty);let _=move old;read(move selected)",
        "var n=7;var value:Pick=Pick.Empty;let selected=install(&mut value,&mut n);let parent=inspect(&value);parent+read(move selected)",
        "var n=1;var m=2;var left=Pick.Full(&mut n);var right=Pick.Full(&mut m);let selected=rebind(&mut left,&mut right);let parent=inspect(&right);parent+read(move selected)",
        "var n=1;var m=2;var value:Pick=Pick.Empty;let first=install(&mut value,&mut n);let second=install(&mut value,&mut m);read(move first)+read(move second)",
    ] {
        let error = vero::check_source(&format!("{TYPES}\nfn main()->I64{{{body}}}"))
            .err()
            .expect("live children suspend conflicting referenced parents");
        assert_eq!(error.code, "B002", "{}", error.message);
    }
}

#[test]
fn readonly_and_rootless_producers_cannot_supply_exclusive_payload_access() {
    for (declaration, body, code) in [
        (
            "fn bad['slot,'data](value:&'slot Pick['data])->Unit{match &mut *value{Pick.Empty=>{},Pick.Full(p)=>{**p=9}}}",
            "0",
            "B004",
        ),
        (
            "fn bad['slot,'data](value:&'slot mut Pick['data])->Unit{match &*value{Pick.Empty=>{},Pick.Full(p)=>{**p=9}}}",
            "0",
            "B004",
        ),
        (
            "fn ghost()->&'static mut Pick['static]{ghost()}",
            "read(child['static,'static](ghost()))",
            "B002",
        ),
        (
            "fn ghost()->Pick['static]{ghost()}",
            "var value=ghost();read(child(&mut value))",
            "B002",
        ),
        ("fn ghost()->Pick['static]{ghost()}", "0", "B002"),
        (
            "fn bad['slot,'data](value:&'slot mut Result[&'data mut I64,IoError])->Result[&'data mut I64,IoError]{let p=(*value)?;Ok(move p)}",
            "0",
            "B001",
        ),
    ] {
        let error =
            vero::check_source(&format!("{TYPES}\n{declaration}\nfn main()->I64{{{body}}}"))
                .err()
                .expect("referenced sums do not confer missing DATA or writable ownership");
        assert_eq!(error.code, code, "{body}: {}", error.message);
    }
}

#[test]
fn finite_descriptor_choices_waive_only_their_current_reflexive_holder() {
    let pair = "struct Pair['a]{left:&'a mut I64,right:&'a mut I64}";
    vero::check_source(&format!("{pair}\nfn main()->I64{{var a=1;var b=2;var pair=Pair{{left:&mut a,right:&mut b}};let selected=if true{{&mut pair.left}}else{{&mut pair.right}};**selected=3;*pair.left+*pair.right}}" )).unwrap();
    for body in [
        "var n=1;let parent=&mut n;let child=&mut *parent;var pair=Pair{left:move parent,right:move child};let selected=if true{&mut pair.left}else{&mut pair.right};**selected=3;*pair.right",
        "var a=1;var b=2;var pair=Pair{left:&mut a,right:&mut b};let selected=if true{&mut pair.left}else{&mut pair.right};take(&mut **selected,{**selected=3;0})",
    ] {
        let error = vero::check_source(&format!(
            "{pair}\nfn take(p:&mut I64,n:I64)->I64{{*p+n}}\nfn main()->I64{{{body}}}"
        ))
        .err()
        .expect("a holder choice cannot waive cross-candidate conflicts or reservations");
        assert_eq!(error.code, "B002", "{}", error.message);
    }
    // Ambiguous finite destruction checks payloads as alternatives. The input
    // objects' tags stay unknown; choosing one does not refine every owner.
    vero::check_source(r#"
struct Edit['a]{value:&'a mut I64}
impl['a] Drop for Edit['a]{fn drop(self:&mut Edit['a])->Unit{*self.value=*self.value+1}}
enum Work['a]{Empty,Left(Edit['a]),Right(Edit['a])}
fn clear['a](first:Bool,left:&mut Work['a],right:&mut Work['a])->Unit{let dest=if first{&mut *left}else{&mut *right};*dest=Work.Empty}
fn main()->I64{0}
"#).unwrap();
}

const CHOSEN_REPLACEMENT: &str = r#"
struct Edit['a]{value:&'a mut I64}
impl['a] Drop for Edit['a]{fn drop(self:&mut Edit['a])->Unit{*self.value=*self.value+1;let _=print_i64(*self.value)}}
enum Work['a]{Empty,Left(Edit['a]),Right(Edit['a])}
fn clear['a](first:Bool,left:&mut Work['a],right:&mut Work['a])->Unit{
    let destination=if first{&mut *left}else{&mut *right}
    *destination=Work.Empty
}
struct WorkPair['a]{left:Work['a],right:Work['a]}
fn clear_owned['a](first:Bool,var left:Work['a],var right:Work['a])->WorkPair['a]{
    let destination=if first{&mut left}else{&mut right}
    *destination=Work.Empty
    WorkPair{left:move left,right:move right}
}
fn install_owned['a](first:Bool,var left:Work['a],var right:Work['a],value:Work['a])->WorkPair['a]{
    let destination=if first{&mut left}else{&mut right}
    *destination=move value
    WorkPair{left:move left,right:move right}
}
"#;

#[test]
fn chosen_replacement_keeps_cleanup_and_installation_on_one_original_owner() {
    let directory = Directory::new();
    let binary = directory.build(&format!(r#"
{CHOSEN_REPLACEMENT}
fn exercise(first:Bool,replace:Bool)->Unit{{
    var n=0
    var m=10
    var k=20
    {{
        var left=Work.Left(Edit{{value:&mut n}})
        var right=Work.Left(Edit{{value:&mut m}})
        let WorkPair{{left:left,right:right}}=if replace{{install_owned(first,move left,move right,Work.Right(Edit{{value:&mut k}}))}}else{{clear_owned(first,move left,move right)}}
    }}
    let _=print_i64(n)
    let _=print_i64(m)
    let _=print_i64(k)
}}
fn main()->I64{{exercise(true,false);exercise(false,false);exercise(true,true);exercise(false,true);0}}
"#), "chosen-replacement-cleanup");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n11\n1\n11\n20\n11\n1\n1\n11\n20\n1\n11\n21\n1\n11\n21\n11\n21\n1\n1\n11\n21\n",
        b"",
    );
    let pair_binary = directory.build(r#"
struct EditPair['a]{first:&'a mut I64,second:&'a mut I64}
impl['a] Drop for EditPair['a]{fn drop(self:&mut EditPair['a])->Unit{*self.first=*self.first+1;*self.second=*self.second+2}}
enum PairWork['a]{Empty,Full(EditPair['a])}
struct PairWorks['a]{left:PairWork['a],right:PairWork['a]}
fn clear['a](first:Bool,var left:PairWork['a],var right:PairWork['a])->PairWorks['a]{let destination=if first{&mut left}else{&mut right};*destination=PairWork.Empty;PairWorks{left:move left,right:move right}}
fn exercise(first:Bool)->Unit{
    var n1=0;var n2=0;var m1=10;var m2=10
    {let left=PairWork.Full(EditPair{first:&mut n1,second:&mut n2});let right=PairWork.Full(EditPair{first:&mut m1,second:&mut m2});let PairWorks{left:left,right:right}=clear(first,move left,move right)}
    let _=print_i64(n1);let _=print_i64(n2);let _=print_i64(m1);let _=print_i64(m2)
}
fn main()->I64{exercise(true);exercise(false);0}
"#, "chosen-multiple-slot-effects");
    expect(
        &Command::new(pair_binary).output().unwrap(),
        0,
        b"1\n2\n11\n12\n1\n2\n11\n12\n",
        b"",
    );
    // A narrowed cursor keeps its still-current source holder identity. This
    // cannot waive another candidate, child, or argument reservation.
    vero::check_source(
        r#"
struct Item{n:I64}
impl Drop for Item{fn drop(self:&mut Item)->Unit{}}
struct Slots['a]{left:&'a mut Item,right:&'a mut Item}
fn probe(first:Bool)->I64{
    var left=Item{n:1};var right=Item{n:2}
    var slots=Slots{left:&mut left,right:&mut right}
    let chosen=if first{&mut slots.left}else{&mut slots.right}
    **chosen=Item{n:3}
    slots.left.n+slots.right.n
}
fn alive(first:Bool)->I64{
    var left=Item{n:1};var right=Item{n:2}
    let chosen=if first{&mut left}else{&mut right}
    *chosen=Item{n:3}
    chosen.n
}
fn main()->I64{probe(true)+probe(false)+alive(true)+alive(false)}
"#,
    )
    .unwrap();
    // Reusing the same source sites is a finite loop summary, not a fresh
    // authority epoch. Both direct address alternatives remain checked.
    vero::check_source(&format!(r#"
{CHOSEN_REPLACEMENT}
fn repeat['a](first:Bool,var left:Work['a],var right:Work['a])->WorkPair['a]{{
    var count=0
    while count<2{{let destination=if first{{&mut left}}else{{&mut right}};*destination=Work.Empty;count=count+1}}
    WorkPair{{left:move left,right:move right}}
}}
fn main()->I64{{var n=0;var m=10;{{let left=Work.Left(Edit{{value:&mut n}});let right=Work.Right(Edit{{value:&mut m}});let WorkPair{{left:left,right:right}}=repeat(true,move left,move right)}};n+m}}
"#)).unwrap();
}

#[test]
fn chosen_replacement_preserves_original_live_aliases() {
    // A broken helper must not masquerade as the caller's expected B002.
    vero::check_source(&format!("{CHOSEN_REPLACEMENT}\nfn main()->I64{{0}}")).unwrap();
    for body in [
        "var n=0;var m=10;var left=Work.Left(Edit{value:&mut n});var right=Work.Right(Edit{value:&mut m});let selected=if true{&mut left}else{&mut right};let alias=&*selected;*selected=Work.Empty;match alias{Work.Empty=>{0},Work.Left(e)=>{*e.value},Work.Right(e)=>{*e.value}}",
        "var n=0;var m=10;var k=20;var left=Work.Left(Edit{value:&mut n});var right=Work.Right(Edit{value:&mut m});let child=match &mut left{Work.Empty=>{&mut k},Work.Left(e)=>{&mut *e.value},Work.Right(e)=>{&mut *e.value}};clear(false,&mut left,&mut right);*child",
    ] {
        let error = vero::check_source(&format!("{CHOSEN_REPLACEMENT}\nfn main()->I64{{{body}}}"))
            .err()
            .expect("every destination retains original DATA and suspension obligations");
        assert_eq!(error.code, "B002", "{}", error.message);
    }
}

#[test]
fn selected_recursive_references_preserve_supplied_data() {
    // These recursive prototypes are checked, not executed. Their contract
    // remains grounded in the ready incoming Work, not a private body route.
    let declarations = format!(
        "{CHOSEN_REPLACEMENT}\n\
         fn relay['a,'b](value:&'a mut Work['b])->&'a mut Work['b]{{relay(move value)}}\n\
         fn clear_one['a](value:&mut Work['a])->Unit{{*value=Work.Empty}}\n\
         fn clear_ref['a](value:&mut Work['a])->Unit{{*value=Work.Empty}}"
    );
    for operation in [
        "*selected=Work.Empty",
        "clear_one(&mut *selected)",
        "clear_ref(move selected)",
    ] {
        vero::check_source(&format!(
            "{declarations}\nfn main()->I64{{\
             var n=0;var m=10;var left=Work.Left(Edit{{value:&mut n}});\
             var right=Work.Right(Edit{{value:&mut m}});\
             let selected=if true{{&mut left}}else{{relay(&mut right)}};{operation};0}}"
        ))
        .unwrap();
    }
}

#[test]
fn selected_mutable_calls_correlate_original_slots_and_returned_owners() {
    let directory = Directory::new();
    let binary = directory.build(&format!(r#"
{CHOSEN_REPLACEMENT}
struct Envelope['a]{{item:Work['a]}}
fn clear_one['a](value:&mut Work['a])->Unit{{*value=Work.Empty}}
fn take_one['a](value:&mut Work['a])->Work['a]{{replace(value,Work.Empty)}}
fn exercise(first:Bool,take:Bool)->Unit{{
    var n=0;var m=10
    {{
        var left=Envelope{{item:Work.Left(Edit{{value:&mut n}})}}
        var right=Envelope{{item:Work.Right(Edit{{value:&mut m}})}}
        let selected=if first{{&mut left}}else{{&mut right}}
        if take{{let removed=take_one(&mut selected.item);let _=move removed}}else{{clear_one(&mut selected.item)}}
    }}
    let _=print_i64(n);let _=print_i64(m)
}}
fn via_owned['data](first:Bool,var left:Work['data],var right:Work['data])->WorkPair['data]{{
    let selected=if first{{&mut left}}else{{&mut right}}
    clear_one(&mut *selected)
    WorkPair{{left:move left,right:move right}}
}}
fn exercise_owned(first:Bool)->Unit{{
    var n=0;var m=10
    {{let left=Work.Left(Edit{{value:&mut n}});let right=Work.Left(Edit{{value:&mut m}});let WorkPair{{left:left,right:right}}=via_owned(first,move left,move right)}}
    let _=print_i64(n);let _=print_i64(m)
}}
fn main()->I64{{exercise(true,false);exercise(false,false);exercise(true,true);exercise(false,true);exercise_owned(true);exercise_owned(false);0}}
"#), "selected-mutable-calls");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n11\n1\n11\n11\n1\n1\n11\n1\n11\n1\n11\n11\n1\n1\n11\n1\n11\n1\n11\n11\n1\n1\n11\n",
        b"",
    );
    let peers = directory.build(
        r#"
struct Pair['a]{first:&'a mut I64,second:&'a mut I64}
struct Pairs['a]{left:Pair['a],right:Pair['a]}
fn swap_one['a](var value:Pair['a])->Pair['a]{swap(&mut value.first,&mut value.second);move value}
fn swap_pair['a](first:Bool,left:Pair['a],right:Pair['a])->Pairs['a]{if first{Pairs{left:swap_one(move left),right:move right}}else{Pairs{left:move left,right:swap_one(move right)}}}
fn exercise(first:Bool)->Unit{
    var n1=1;var n2=2;var m1=10;var m2=20
    {
        var left=Pair{first:&mut n1,second:&mut n2};var right=Pair{first:&mut m1,second:&mut m2}
        let Pairs{left:left,right:right}=swap_pair(first,move left,move right)
        *left.first=*left.first+1;*left.second=*left.second+2
        *right.first=*right.first+1;*right.second=*right.second+2
    }
    let _=print_i64(n1);let _=print_i64(n2);let _=print_i64(m1);let _=print_i64(m2)
}
fn main()->I64{exercise(true);exercise(false);0}
"#,
        "selected-call-peer-slots",
    );
    expect(
        &Command::new(peers).output().unwrap(),
        0,
        b"3\n3\n11\n22\n2\n4\n12\n21\n",
        b"",
    );
    let rebound = directory.build(r#"
fn install['a](value:&mut &'a mut I64,replacement:&'a mut I64,ignored:I64)->Unit{*value=move replacement}
fn main()->I64{
    var n=0;var m=10;var k=20
    {
        var left=&mut n;var right=&mut m;var cursor=&mut left
        install(&mut *cursor,&mut k,{cursor=&mut right;0})
        *left=*left+1;*right=*right+2
    }
    let _=print_i64(n);let _=print_i64(m);let _=print_i64(k);0
}
"#, "mutable-call-frozen-address");
    expect(
        &Command::new(rebound).output().unwrap(),
        0,
        b"0\n12\n21\n",
        b"",
    );
    // Reusing one call site must not reinterpret accumulated output loan roots
    // as singleton addresses or manufacture a fresh authority epoch.
    vero::check_source(&format!(
        r#"
{CHOSEN_REPLACEMENT}
struct TakenPair['a]{{left:Work['a],right:Work['a],removed:Work['a]}}
fn take_pair['a](first:Bool,var left:Work['a],var right:Work['a])->TakenPair['a]{{
    if first{{
        let removed=replace(&mut left,Work.Empty)
        TakenPair{{left:move left,right:move right,removed:move removed}}
    }}else{{
        let removed=replace(&mut right,Work.Empty)
        TakenPair{{left:move left,right:move right,removed:move removed}}
    }}
}}
fn main()->I64{{
    var n=0;var m=10
    {{
        var left=Work.Left(Edit{{value:&mut n}});var right=Work.Left(Edit{{value:&mut m}})
        var saved=Work.Empty;var count=0
        while count<2{{
            let TakenPair{{left:next_left,right:next_right,removed:current}}=take_pair(true,move left,move right)
            left=move next_left;right=move next_right
            if count==0{{saved=move current}}else{{let _=move current}}
            count=count+1
        }}
        let _=move saved
    }}
    n+m
}}
"#
    ))
    .unwrap();
}

#[test]
fn selected_calls_preserve_preparation_data_and_live_child_obligations() {
    let declarations = format!(
        r#"
{CHOSEN_REPLACEMENT}
fn clear_one['a](value:&mut Work['a])->Unit{{*value=Work.Empty}}
fn both['a](left:&mut Work['a],right:&mut Work['a])->Unit{{*left=Work.Empty;*right=Work.Empty}}
fn later['a](value:&mut Work['a],n:I64)->Unit{{*value=Work.Empty}}
fn child['slot,'data](value:&'slot mut Work['data])->Work['slot]{{match &mut *value{{Work.Empty=>{{Work.Empty}},Work.Left(e)=>{{Work.Left(Edit{{value:&mut *e.value}})}},Work.Right(e)=>{{Work.Right(Edit{{value:&mut *e.value}})}}}}}}
"#
    );
    // Qualify every helper before checking each caller's rejection.
    vero::check_source(&format!("{declarations}\nfn main()->I64{{0}}")).unwrap();
    for body in [
        "var n=0;var m=10;var left=Work.Left(Edit{value:&mut n});var right=Work.Right(Edit{value:&mut m});let selected=if true{&mut left}else{&mut right};let alias=&*selected;clear_one(&mut *selected);match alias{Work.Empty=>{0},Work.Left(e)=>{*e.value},Work.Right(e)=>{*e.value}}",
        "var n=0;var m=10;var left=Work.Left(Edit{value:&mut n});var right=Work.Right(Edit{value:&mut m});let selected=if true{&mut left}else{&mut right};both(&mut *selected,&mut right);0",
        "var n=0;var m=10;var left=Work.Left(Edit{value:&mut n});var right=Work.Right(Edit{value:&mut m});let selected=if true{&mut left}else{&mut right};later(&mut *selected,{clear(false,&mut left,&mut right);0});0",
        "var n=0;var m=10;var left=Work.Left(Edit{value:&mut n});var right=Work.Left(Edit{value:&mut m});var saved=Work.Empty;var count=0;while count<2{let selected=if true{&mut left}else{&mut right};let current=child(&mut *selected);if count==0{saved=move current}else{let _=move current};count=count+1};let _=move saved;0",
    ] {
        let error = vero::check_source(&format!("{declarations}\nfn main()->I64{{{body}}}"))
            .err()
            .expect("selection cannot waive original preparation or DATA obligations");
        assert_eq!(error.code, "B002", "{}", error.message);
    }
}

// These outputs own whole displaced Work values, not children lent through a
// continuing descriptor slot. Their data origins can therefore survive rebinding.
const SELECTED_REFERENCES: &str = r#"
fn clear_ref['slot,'data](value:&'slot mut Work['data])->Unit{*value=Work.Empty}
fn rebind_ref['slot,'data](value:&mut &'slot mut Work['data],replacement:&'slot mut Work['data])->Work['data]{
    **value=Work.Empty
    *value=move replacement
    replace(&mut **value,Work.Empty)
}
fn take_previous_ref['slot,'data](value:&mut &'slot mut Work['data],replacement:&'slot mut Work['data])->Work['data]{
    let previous=replace(value,move replacement)
    replace(previous,Work.Empty)
}
"#;

#[test]
fn native_selected_reference_calls_clear_both_finite_choices() {
    let directory = Directory::new();
    let binary = directory.build(
        &format!(
            r#"
{CHOSEN_REPLACEMENT}
fn clear_ref['slot,'data](value:&'slot mut Work['data])->Unit{{*value=Work.Empty}}
fn exercise(first:Bool)->Unit{{
    var n=0;var m=10
    {{
        var left=Work.Left(Edit{{value:&mut n}})
        var right=Work.Left(Edit{{value:&mut m}})
        let selected=if first{{&mut left}}else{{&mut right}}
        clear_ref(selected)
    }}
    let _=print_i64(n);let _=print_i64(m)
}}
fn main()->I64{{exercise(true);exercise(false);0}}
"#
        ),
        "selected-reference-calls",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n11\n1\n11\n11\n1\n1\n11\n",
        b"",
    );
}

#[test]
fn native_descriptor_rebinding_preserves_acquisition_and_actual_result_owners() {
    let directory = Directory::new();
    let mut source = format!("{CHOSEN_REPLACEMENT}\n{SELECTED_REFERENCES}");
    // The same public header returns different actual owners in these bodies.
    // Result acquisition uses the closed caller context, not either body's tags.
    for helper in ["rebind_ref", "take_previous_ref"] {
        source.push_str(&format!(
            r#"
fn exercise_{helper}(first:Bool)->Unit{{
    var n=0;var m=10;var k=20
    {{
        var left=Work.Left(Edit{{value:&mut n}})
        var right=Work.Left(Edit{{value:&mut m}})
        var third=Work.Right(Edit{{value:&mut k}})
        var selected=if first{{&mut left}}else{{&mut right}}
        let output={helper}(&mut selected,&mut third)
        clear_ref(&mut left)
        match &mut third{{Work.Empty=>{{}},Work.Left(e)=>{{*e.value=*e.value+1}},Work.Right(e)=>{{*e.value=*e.value+1}}}}
        let _=print_i64(90)
        let _=move output
    }}
    let _=print_i64(n+m+k)
}}
"#
        ));
    }
    source.push_str(
        r#"
fn main()->I64{
 exercise_rebind_ref(true);exercise_rebind_ref(false)
 exercise_take_previous_ref(true);exercise_take_previous_ref(false);0
}
"#,
    );
    let binary = directory.build(&source, "rebound-result-owners");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n90\n21\n11\n33\n11\n1\n90\n21\n33\n90\n1\n22\n11\n34\n1\n90\n11\n22\n34\n",
        b"",
    );
}

#[test]
fn selected_reference_calls_preserve_aliases_and_backing_retention() {
    let declarations = format!(
        r#"
{CHOSEN_REPLACEMENT}
{SELECTED_REFERENCES}
"#
    );
    vero::check_source(&format!("{declarations}\nfn main()->I64{{0}}")).unwrap();
    // Displaced Work owns its descriptors: current metadata may be reused, as
    // exercised above. Neither that compatibility nor whole-owner cleanup
    // identifies which original backing the result retains.
    for (body, conflicting_use) in [
        (
            "var n=0;var m=10;var left=Work.Left(Edit{value:&mut n});var right=Work.Right(Edit{value:&mut m});let selected=if true{&mut left}else{&mut right};let alias=&*selected;clear_ref(move selected);match alias{Work.Empty=>{0},Work.Left(e)=>{*e.value},Work.Right(e)=>{*e.value}}",
            "move selected",
        ),
        (
            "var n=0;var m=10;var k=20;var left=Work.Left(Edit{value:&mut n});var right=Work.Left(Edit{value:&mut m});var third=Work.Right(Edit{value:&mut k});var selected=if true{&mut left}else{&mut right};let child=take_previous_ref(&mut selected,&mut third);let _=move left;let _=move right;let _=move third;n=1;let _=move child;0",
            "n",
        ),
        (
            "var n=0;var m=10;var k=20;var left=Work.Left(Edit{value:&mut n});var right=Work.Left(Edit{value:&mut m});var third=Work.Right(Edit{value:&mut k});var selected=if true{&mut left}else{&mut right};let child=take_previous_ref(&mut selected,&mut third);let _=move left;let _=move right;let _=move third;k=21;let _=move child;0",
            "k",
        ),
    ] {
        let source = format!("{declarations}\nfn main()->I64{{{body}}}");
        let error = vero::check_source(&source)
            .err()
            .expect("aliases and possible result backings stay protected");
        assert_eq!(error.code, "B002", "{error:?}");
        assert_eq!(
            &source[error.span.start..error.span.end],
            conflicting_use,
            "{error:?}"
        );
    }
}

const CLEANUP: &str = r#"
struct Watch['slot,'data]{target:&'slot mut Pick['data]}
impl['slot,'data] Drop for Watch['slot,'data]{fn drop(self:&mut Watch['slot,'data])->Unit{match &mut *self.target{Pick.Empty=>{},Pick.Full(p)=>{**p=**p+1}}}}
struct Clear['slot,'data]{target:&'slot mut Pick['data]}
impl['slot,'data] Drop for Clear['slot,'data]{fn drop(self:&mut Clear['slot,'data])->Unit{let old=replace(&mut *self.target,Pick.Empty);let _=move old}}
struct Observe['slot,'data]{value:&'slot Pick['data]}
impl['slot,'data] Drop for Observe['slot,'data]{fn drop(self:&mut Observe['slot,'data])->Unit{}}
"#;

#[test]
fn referenced_payload_cleanup_checks_nested_dependencies_even_for_empty_hooks() {
    vero::check_source(&format!("{TYPES}\n{CLEANUP}\nfn main()->I64{{0}}")).unwrap();
    for (declaration, body) in [
        (
            "",
            "var n=7;var value=Pick.Full(&mut n);let selected=child(&mut value);{let watch=Watch{target:&mut value}};read(move selected)",
        ),
        (
            "fn ghost_read()->&'static Pick['static]{ghost_read()}",
            "let observer=Observe{value:ghost_read()};0",
        ),
    ] {
        let error = vero::check_source(&format!(
            "{TYPES}\n{CLEANUP}\n{declaration}\nfn main()->I64{{{body}}}"
        ))
        .err()
        .expect("implicit cleanup retains ancestor validity and parent suspension");
        assert_eq!(error.code, "B002", "{}", error.message);
        let source = format!("{TYPES}\n{CLEANUP}\n{declaration}\nfn main()->I64{{{body}}}");
        let owner = if declaration.is_empty() {
            "fn main"
        } else {
            "fn ghost_read"
        };
        assert!(error.span.start >= source.find(owner).unwrap());
    }
    let directory = Directory::new();
    let binary = directory.build(
        &format!(
            r#"
{TYPES}
{CLEANUP}
fn main()->I64{{
    var empty:Pick['static]=Pick.Empty
    {{let watch=Watch{{target:&mut empty}}}}
    var n=7
    var value=Pick.Full(&mut n)
    {{let watch=Watch{{target:&mut value}}}}
    let _=print_i64(inspect(&value))
    {{let clear=Clear{{target:&mut value}}}}
    let _=print_i64(inspect(&value))
    let _=print_i64(n)
    0
}}
"#
        ),
        "referenced-exclusive-cleanup",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"8\n0\n8\n",
        b"",
    );
}

#[test]
fn owning_results_keep_current_cleanup_payloads_jointly_usable() {
    let directory = Directory::new();
    let binary=directory.build(r#"
struct Edit['a]{value:&'a mut I64}
impl['a] Drop for Edit['a]{fn drop(self:&mut Edit['a])->Unit{*self.value=*self.value+1}}
enum Work['a]{Empty,Left(Edit['a]),Right(Edit['a])}
struct WorkPair['a]{left:Work['a],right:Work['a]}
fn noop['a](left:Work['a],right:Work['a])->WorkPair['a]{WorkPair{left:move left,right:move right}}
fn main()->I64{
    var n=0
    var m=10
    {let left=Work.Left(Edit{value:&mut n});let right=Work.Right(Edit{value:&mut m});let WorkPair{left:left,right:right}=noop(move left,move right)}
    let _=print_i64(n)
    let _=print_i64(m)
    0
}
"#,"mutable-cleanup-argument-slots");
    expect(&Command::new(binary).output().unwrap(), 0, b"1\n11\n", b"");
}

#[test]
fn native_referenced_payloads_install_and_rebind_without_retargeting_children() {
    let directory = Directory::new();
    let binary = directory.build(&format!(r#"
{TYPES}
fn increment['data](value:Pick['data])->Unit{{match value{{Pick.Empty=>{{}},Pick.Full(p)=>{{*p=*p+1}}}}}}
fn main()->I64{{
    var empty:Pick['static]=Pick.Empty
    let _=print_i64(read(child(&mut empty)))
    let _=print_i64(inspect(&empty))
    var n=7
    var value:Pick=Pick.Empty
    let first=install(&mut value,&mut n)
    increment(move first)
    let _=print_i64(inspect(&value))
    # Exchange the whole descriptor before lending from its new owned storage.
    var old=replace(&mut value,Pick.Empty)
    let old_child=child(&mut old)
    increment(move old_child)
    let _=move old
    let _=print_i64(n)
    var a=1
    var b=2
    var left=Pick.Full(&mut a)
    var right=Pick.Full(&mut b)
    var Picks{{original:left,selected:right}}=rebind_owned(move left,move right)
    let selected=child(&mut right)
    let _=print_i64(inspect(&left))
    increment(move selected)
    let _=print_i64(inspect(&right))
    var c=3
    var result:Result[&mut I64,IoError]=Ok(&mut c)
    increment(result_child(&mut result))
    let _=print_i64(read(result_child(&mut result)))
    var failed:Result[&'static mut I64,IoError]=Err(IoError.Read)
    let _=print_i64(read(result_child(&mut failed)))
    var Picks{{original:left,selected:right}}=increment_choice(move left,move right,true)
    var Picks{{original:left,selected:right}}=increment_choice(move left,move right,false)
    let _=print_i64(inspect(&left))
    let _=print_i64(inspect(&right))
    # Trusted whole descriptor transfer keeps the original pointee after rebinding.
    {{
        var cursor=&mut left
        let previous=replace(&mut cursor,&mut right)
        increment(child(move previous))
        increment(child(&mut *cursor))
    }}
    let _=print_i64(inspect(&left))
    let _=print_i64(inspect(&right))
    # A local owned descriptor is not continuing borrowed descriptor storage.
    var x=30
    var y=40
    {{
        var parent=&mut x
        let previous=&mut *parent
        parent=&mut y
        *previous=*previous+1
        *parent=*parent+2
    }}
    let _=print_i64(x)
    let _=print_i64(y)
    0
}}
"#), "referenced-exclusive-payloads");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"0\n0\n8\n9\n1\n3\n4\n0\n2\n4\n3\n5\n31\n42\n",
        b"",
    );
}
