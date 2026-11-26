use crate::support;

use std::process::Command;
use support::{Directory, expect};

const TYPES: &str = r#"
enum Pick[origin data]{Empty,Full(mut[data] i64)}
fn read[origin data](value:Pick[origin data])->i64{match value{Pick.Empty=>{0},Pick.Full(p)=>{deref p}}}
fn inspect[origin slot,origin data](value:ref[slot] Pick[origin data])->i64{match value{Pick.Empty=>{0},Pick.Full(p)=>{deref deref p}}}
fn child[origin slot,origin data](value:mut[slot] Pick[origin data])->Pick[origin slot]{match mut deref value{Pick.Empty=>{Pick.Empty},Pick.Full(p)=>{Pick.Full(mut deref deref p)}}}
fn install[origin slot,origin data](value:mut[slot] Pick[origin data],parent:mut[data] i64)->Pick[origin slot]{let old=replace(mut deref value,Pick.Full(move parent));let _=move old;child(move value)}
fn rebind[origin slot,origin data](var original:mut[slot] Pick[origin data],other:mut[slot] Pick[origin data])->Pick[origin slot]{original=move other;child(move original)}
fn result_child[origin slot,origin data](value:mut[slot] Result[mut[data] i64,IoError])->Pick[origin slot]{match mut deref value{Ok(p)=>{Pick.Full(mut deref deref p)},Err(_)=>{Pick.Empty}}}
enum Pointer[origin slot,origin data]{Empty,Full(mut[slot] Pick[origin data])}
fn deep[origin slot,origin data](value:Pointer[origin slot,origin data])->Pick[origin slot]{match value{Pointer.Empty=>{Pick.Empty},Pointer.Full(p)=>{child(move p)}}}
fn touch[origin outer,origin slot,origin data](value:mut[outer] Pointer[origin slot,origin data])->void{}
struct Picks[origin data]{original:Pick[origin data],selected:Pick[origin data]}
fn rebind_owned[origin data](var original:Pick[origin data],other:Pick[origin data])->Picks[origin data]{let previous=replace(mut original,move other);Picks{original:move previous,selected:move original}}
fn increment_choice[origin data](var left:Pick[origin data],var right:Pick[origin data],first:bool)->Picks[origin data]{let selected=if first{mut left}else{mut right};match mut deref selected{Pick.Empty=>{},Pick.Full(p)=>{deref deref p=deref deref p+1}};Picks{original:move left,selected:move right}}
"#;

#[test]
fn referenced_payloads_preserve_original_slots_and_displaced_children() {
    for body in [
        "var empty:Pick[origin static]=Pick.Empty;read(child(mut empty))+inspect(ref empty)",
        "var n=7;var value=Pick.Full(mut n);let selected=child(mut value);let _=read(move selected);inspect(ref value)",
        "var n=7;var value:Pick=Pick.Empty;let selected=install(mut value,mut n);let _=read(move selected);inspect(ref value)",
        "var n=7;var value=Pick.Full(mut n);var old=replace(mut value,Pick.Empty);let selected=child(mut old);inspect(ref value)+read(move selected)",
        "var n=1;var m=2;let left=Pick.Full(mut n);let right=Pick.Full(mut m);var Picks{original:left,selected:right}=rebind_owned(move left,move right);let selected=child(mut right);let independent=inspect(ref left);independent+read(move selected)",
        "var n=7;var value:Result[mut i64,IoError]=Ok(mut n);read(result_child(mut value))",
        "var empty:Pick[origin static]=Pick.Empty;read(deep(Pointer.Full(mut empty)))",
        "var n=7;var value=Pick.Full(mut n);read(deep(Pointer.Full(mut value)))",
    ] {
        vero::check_source(&format!("{TYPES}\nfn main()->i64{{{body}}}")).unwrap();
    }
    for body in [
        "var n=7;var value=Pick.Full(mut n);let selected=child(mut value);let parent=inspect(ref value);parent+read(move selected)",
        "var n=7;var value=Pick.Full(mut n);let selected=child(mut value);let old=replace(mut value,Pick.Empty);let _=move old;read(move selected)",
        "var n=7;var value:Pick=Pick.Empty;let selected=install(mut value,mut n);let parent=inspect(ref value);parent+read(move selected)",
        "var n=1;var m=2;var left=Pick.Full(mut n);var right=Pick.Full(mut m);let selected=rebind(mut left,mut right);let parent=inspect(ref right);parent+read(move selected)",
        "var n=1;var m=2;var value:Pick=Pick.Empty;let first=install(mut value,mut n);let second=install(mut value,mut m);read(move first)+read(move second)",
    ] {
        let error = vero::check_source(&format!("{TYPES}\nfn main()->i64{{{body}}}"))
            .err()
            .expect("live children suspend conflicting referenced parents");
        assert_eq!(error.code, "B002", "{}", error.message);
    }
}

#[test]
fn referenced_payload_access_preserves_readonly_and_ownership_limits() {
    for (declaration, body, code) in [
        (
            "fn bad[origin slot,origin data](value:ref[slot] Pick[origin data])->void{match mut deref value{Pick.Empty=>{},Pick.Full(p)=>{deref deref p=9}}}",
            "0",
            "B004",
        ),
        (
            "fn bad[origin slot,origin data](value:mut[slot] Pick[origin data])->void{match ref deref value{Pick.Empty=>{},Pick.Full(p)=>{deref deref p=9}}}",
            "0",
            "B004",
        ),
        (
            "fn bad[origin slot,origin data](value:mut[slot] Result[mut[data] i64,IoError])->Result[mut[data] i64,IoError]{let p=(deref value)?;Ok(move p)}",
            "0",
            "B001",
        ),
    ] {
        let error =
            vero::check_source(&format!("{TYPES}\n{declaration}\nfn main()->i64{{{body}}}"))
                .err()
                .expect("referenced sums do not confer writable ownership");
        assert_eq!(error.code, code, "{body}: {}", error.message);
    }
    // The root reference's contract does not supply the independent descriptor
    // roles inside a referent with no incoming owner.
    let error = vero::check_source(&format!(
        "{TYPES}\nfn ghost()->mut[static] Pick[origin static]{{ghost()}}\nfn main()->i64{{read(child[origin static,origin static](ghost()))}}"
    )).err().expect("unestablished referenced payload");
    assert_eq!(error.code, "B002", "{}", error.message);
    // The public postconditions also apply to recursive calls. These programs
    // are checked, not run: no payload access follows a normally returning call.
    for (declaration, body) in [
        (
            "fn ghost()->Pick[origin static]{ghost()}",
            "var value=ghost();read(child(mut value))",
        ),
        ("fn ghost()->Pick[origin static]{ghost()}", "0"),
    ] {
        vero::check_source(&format!("{TYPES}\n{declaration}\nfn main()->i64{{{body}}}")).unwrap();
    }
}

#[test]
fn finite_descriptor_choices_waive_only_their_current_reflexive_holder() {
    let pair = "struct Pair[origin a]{left:mut[a] i64,right:mut[a] i64}";
    vero::check_source(&format!("{pair}\nfn main()->i64{{var a=1;var b=2;var pair=Pair{{left:mut a,right:mut b}};let selected=if true{{mut pair.left}}else{{mut pair.right}};deref deref selected=3;deref pair.left+deref pair.right}}" )).unwrap();
    for body in [
        "var n=1;let parent=mut n;let child=mut deref parent;var pair=Pair{left:move parent,right:move child};let selected=if true{mut pair.left}else{mut pair.right};deref deref selected=3;deref pair.right",
        "var a=1;var b=2;var pair=Pair{left:mut a,right:mut b};let selected=if true{mut pair.left}else{mut pair.right};take(mut deref deref selected,{deref deref selected=3;0})",
    ] {
        let error = vero::check_source(&format!(
            "{pair}\nfn take(p:mut i64,n:i64)->i64{{deref p+n}}\nfn main()->i64{{{body}}}"
        ))
        .err()
        .expect("a holder choice cannot waive cross-candidate conflicts or reservations");
        assert_eq!(error.code, "B002", "{}", error.message);
    }
    // Ambiguous finite destruction checks payloads as alternatives. The input
    // objects' tags stay unknown; choosing one does not refine every owner.
    vero::check_source(r#"
struct Edit[origin a]{value:mut[a] i64}
impl[origin a] Drop for Edit[origin a]{fn drop(self:mut Edit[origin a])->void{deref self.value=deref self.value+1}}
enum Work[origin a]{Empty,Left(Edit[origin a]),Right(Edit[origin a])}
fn clear[origin a](first:bool,left:mut Work[origin a],right:mut Work[origin a])->void{let dest=if first{mut deref left}else{mut deref right};deref dest=Work.Empty}
fn main()->i64{0}
"#).unwrap();
}

const CHOSEN_REPLACEMENT: &str = r#"
struct Edit[origin a]{value:mut[a] i64}
impl[origin a] Drop for Edit[origin a]{fn drop(self:mut Edit[origin a])->void{deref self.value=deref self.value+1;let _=print_i64(deref self.value)}}
enum Work[origin a]{Empty,Left(Edit[origin a]),Right(Edit[origin a])}
fn clear[origin a](first:bool,left:mut Work[origin a],right:mut Work[origin a])->void{
    let destination=if first{mut deref left}else{mut deref right}
    deref destination=Work.Empty
}
struct WorkPair[origin a]{left:Work[origin a],right:Work[origin a]}
fn clear_owned[origin a](first:bool,var left:Work[origin a],var right:Work[origin a])->WorkPair[origin a]{
    let destination=if first{mut left}else{mut right}
    deref destination=Work.Empty
    WorkPair{left:move left,right:move right}
}
fn install_owned[origin a](first:bool,var left:Work[origin a],var right:Work[origin a],value:Work[origin a])->WorkPair[origin a]{
    let destination=if first{mut left}else{mut right}
    deref destination=move value
    WorkPair{left:move left,right:move right}
}
"#;

#[test]
fn chosen_replacement_keeps_cleanup_and_installation_on_one_original_owner() {
    let directory = Directory::new();
    let binary = directory.build(&format!(r#"
{CHOSEN_REPLACEMENT}
fn exercise(first:bool,replace:bool)->void{{
    var n=0
    var m=10
    var k=20
    {{
        var left=Work.Left(Edit{{value:mut n}})
        var right=Work.Left(Edit{{value:mut m}})
        let WorkPair{{left:left,right:right}}=if replace{{install_owned(first,move left,move right,Work.Right(Edit{{value:mut k}}))}}else{{clear_owned(first,move left,move right)}}
    }}
    let _=print_i64(n)
    let _=print_i64(m)
    let _=print_i64(k)
}}
fn main()->i64{{exercise(true,false);exercise(false,false);exercise(true,true);exercise(false,true);0}}
"#), "chosen-replacement-cleanup");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n11\n1\n11\n20\n11\n1\n1\n11\n20\n1\n11\n21\n1\n11\n21\n11\n21\n1\n1\n11\n21\n",
        b"",
    );
    let pair_binary = directory.build(include_str!("../fixtures/referenced_payloads/chosen_replacement_keeps_cleanup_and_installation_on_one_original_owner.vro"), "chosen-multiple-slot-effects");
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
struct Item{n:i64}
impl Drop for Item{fn drop(self:mut Item)->void{}}
struct Slots[origin a]{left:mut[a] Item,right:mut[a] Item}
fn probe(first:bool)->i64{
    var left=Item{n:1};var right=Item{n:2}
    var slots=Slots{left:mut left,right:mut right}
    let chosen=if first{mut slots.left}else{mut slots.right}
    deref deref chosen=Item{n:3}
    slots.left.n+slots.right.n
}
fn alive(first:bool)->i64{
    var left=Item{n:1};var right=Item{n:2}
    let chosen=if first{mut left}else{mut right}
    deref chosen=Item{n:3}
    chosen.n
}
fn main()->i64{probe(true)+probe(false)+alive(true)+alive(false)}
"#,
    )
    .unwrap();
    // Reusing the same source sites is a finite loop summary, not a fresh
    // authority epoch. Both direct address alternatives remain checked.
    vero::check_source(&format!(r#"
{CHOSEN_REPLACEMENT}
fn repeat[origin a](first:bool,var left:Work[origin a],var right:Work[origin a])->WorkPair[origin a]{{
    var count=0
    while count<2{{let destination=if first{{mut left}}else{{mut right}};deref destination=Work.Empty;count=count+1}}
    WorkPair{{left:move left,right:move right}}
}}
fn main()->i64{{var n=0;var m=10;{{let left=Work.Left(Edit{{value:mut n}});let right=Work.Right(Edit{{value:mut m}});let WorkPair{{left:left,right:right}}=repeat(true,move left,move right)}};n+m}}
"#)).unwrap();
}

#[test]
fn chosen_replacement_preserves_original_live_aliases() {
    // A broken helper must not masquerade as the caller's expected B002.
    vero::check_source(&format!("{CHOSEN_REPLACEMENT}\nfn main()->i64{{0}}")).unwrap();
    for body in [
        "var n=0;var m=10;var left=Work.Left(Edit{value:mut n});var right=Work.Right(Edit{value:mut m});let selected=if true{mut left}else{mut right};let alias=ref deref selected;deref selected=Work.Empty;match alias{Work.Empty=>{0},Work.Left(e)=>{deref e.value},Work.Right(e)=>{deref e.value}}",
        "var n=0;var m=10;var k=20;var left=Work.Left(Edit{value:mut n});var right=Work.Right(Edit{value:mut m});let child=match mut left{Work.Empty=>{mut k},Work.Left(e)=>{mut deref e.value},Work.Right(e)=>{mut deref e.value}};clear(false,mut left,mut right);deref child",
    ] {
        let error = vero::check_source(&format!("{CHOSEN_REPLACEMENT}\nfn main()->i64{{{body}}}"))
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
        "{CHOSEN_REPLACEMENT}\nfn relay[origin a,origin b](value:mut[a] Work[origin b])->mut[a] Work[origin b]{{relay(move value)}}\nfn clear_one[origin a](value:mut Work[origin a])->void{{deref value=Work.Empty}}\nfn clear_ref[origin a](value:mut Work[origin a])->void{{deref value=Work.Empty}}"
    );
    for operation in [
        "deref selected=Work.Empty",
        "clear_one(mut deref selected)",
        "clear_ref(move selected)",
    ] {
        vero::check_source(&format!(
            "{declarations}\nfn main()->i64{{var n=0;var m=10;var left=Work.Left(Edit{{value:mut n}});var right=Work.Right(Edit{{value:mut m}});let selected=if true{{mut left}}else{{relay(mut right)}};{operation};0}}"
        ))
        .unwrap();
    }
}

#[test]
fn selected_mutable_calls_correlate_original_slots_and_returned_owners() {
    let directory = Directory::new();
    let binary = directory.build(&format!(r#"
{CHOSEN_REPLACEMENT}
struct Envelope[origin a]{{item:Work[origin a]}}
fn clear_one[origin a](value:mut Work[origin a])->void{{deref value=Work.Empty}}
fn take_one[origin a](value:mut Work[origin a])->Work[origin a]{{replace(value,Work.Empty)}}
fn exercise(first:bool,take:bool)->void{{
    var n=0;var m=10
    {{
        var left=Envelope{{item:Work.Left(Edit{{value:mut n}})}}
        var right=Envelope{{item:Work.Right(Edit{{value:mut m}})}}
        let selected=if first{{mut left}}else{{mut right}}
        if take{{let removed=take_one(mut selected.item);let _=move removed}}else{{clear_one(mut selected.item)}}
    }}
    let _=print_i64(n);let _=print_i64(m)
}}
fn via_owned[origin data](first:bool,var left:Work[origin data],var right:Work[origin data])->WorkPair[origin data]{{
    let selected=if first{{mut left}}else{{mut right}}
    clear_one(mut deref selected)
    WorkPair{{left:move left,right:move right}}
}}
fn exercise_owned(first:bool)->void{{
    var n=0;var m=10
    {{let left=Work.Left(Edit{{value:mut n}});let right=Work.Left(Edit{{value:mut m}});let WorkPair{{left:left,right:right}}=via_owned(first,move left,move right)}}
    let _=print_i64(n);let _=print_i64(m)
}}
fn main()->i64{{exercise(true,false);exercise(false,false);exercise(true,true);exercise(false,true);exercise_owned(true);exercise_owned(false);0}}
"#), "selected-mutable-calls");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n11\n1\n11\n11\n1\n1\n11\n1\n11\n1\n11\n11\n1\n1\n11\n1\n11\n1\n11\n11\n1\n1\n11\n",
        b"",
    );
    let peers = directory.build(
        include_str!("../fixtures/referenced_payloads/selected_mutable_calls_correlate_original_slots_and_returned_owners.vro"),
        "selected-call-peer-slots",
    );
    expect(
        &Command::new(peers).output().unwrap(),
        0,
        b"3\n3\n11\n22\n2\n4\n12\n21\n",
        b"",
    );
    let rebound = directory.build(include_str!("../fixtures/referenced_payloads/selected_mutable_calls_correlate_original_slots_and_returned_owners-2.vro"), "mutable-call-frozen-address");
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
struct TakenPair[origin a]{{left:Work[origin a],right:Work[origin a],removed:Work[origin a]}}
fn take_pair[origin a](first:bool,var left:Work[origin a],var right:Work[origin a])->TakenPair[origin a]{{
    if first{{
        let removed=replace(mut left,Work.Empty)
        TakenPair{{left:move left,right:move right,removed:move removed}}
    }}else{{
        let removed=replace(mut right,Work.Empty)
        TakenPair{{left:move left,right:move right,removed:move removed}}
    }}
}}
fn main()->i64{{
    var n=0;var m=10
    {{
        var left=Work.Left(Edit{{value:mut n}});var right=Work.Left(Edit{{value:mut m}})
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
fn clear_one[origin a](value:mut Work[origin a])->void{{deref value=Work.Empty}}
fn both[origin a](left:mut Work[origin a],right:mut Work[origin a])->void{{deref left=Work.Empty;deref right=Work.Empty}}
fn later[origin a](value:mut Work[origin a],n:i64)->void{{deref value=Work.Empty}}
fn child[origin slot,origin data](value:mut[slot] Work[origin data])->Work[origin slot]{{match mut deref value{{Work.Empty=>{{Work.Empty}},Work.Left(e)=>{{Work.Left(Edit{{value:mut deref e.value}})}},Work.Right(e)=>{{Work.Right(Edit{{value:mut deref e.value}})}}}}}}
"#
    );
    // Qualify every helper before checking each caller's rejection.
    vero::check_source(&format!("{declarations}\nfn main()->i64{{0}}")).unwrap();
    for body in [
        "var n=0;var m=10;var left=Work.Left(Edit{value:mut n});var right=Work.Right(Edit{value:mut m});let selected=if true{mut left}else{mut right};let alias=ref deref selected;clear_one(mut deref selected);match alias{Work.Empty=>{0},Work.Left(e)=>{deref e.value},Work.Right(e)=>{deref e.value}}",
        "var n=0;var m=10;var left=Work.Left(Edit{value:mut n});var right=Work.Right(Edit{value:mut m});let selected=if true{mut left}else{mut right};both(mut deref selected,mut right);0",
        "var n=0;var m=10;var left=Work.Left(Edit{value:mut n});var right=Work.Right(Edit{value:mut m});let selected=if true{mut left}else{mut right};later(mut deref selected,{clear(false,mut left,mut right);0});0",
        "var n=0;var m=10;var left=Work.Left(Edit{value:mut n});var right=Work.Left(Edit{value:mut m});var saved=Work.Empty;var count=0;while count<2{let selected=if true{mut left}else{mut right};let current=child(mut deref selected);if count==0{saved=move current}else{let _=move current};count=count+1};let _=move saved;0",
    ] {
        let error = vero::check_source(&format!("{declarations}\nfn main()->i64{{{body}}}"))
            .err()
            .expect("selection cannot waive original preparation or DATA obligations");
        assert_eq!(error.code, "B002", "{}", error.message);
    }
}

// These outputs own whole displaced Work values, not children lent through a
// continuing descriptor slot. Their data origins can therefore survive rebinding.
const SELECTED_REFERENCES: &str = r#"
fn clear_ref[origin slot,origin data](value:mut[slot] Work[origin data])->void{deref value=Work.Empty}
fn rebind_ref[origin slot,origin data](value:mut mut[slot] Work[origin data],replacement:mut[slot] Work[origin data])->Work[origin data]{
    deref deref value=Work.Empty
    deref value=move replacement
    replace(mut deref deref value,Work.Empty)
}
fn take_previous_ref[origin slot,origin data](value:mut mut[slot] Work[origin data],replacement:mut[slot] Work[origin data])->Work[origin data]{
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
fn clear_ref[origin slot,origin data](value:mut[slot] Work[origin data])->void{{deref value=Work.Empty}}
fn exercise(first:bool)->void{{
    var n=0;var m=10
    {{
        var left=Work.Left(Edit{{value:mut n}})
        var right=Work.Left(Edit{{value:mut m}})
        let selected=if first{{mut left}}else{{mut right}}
        clear_ref(selected)
    }}
    let _=print_i64(n);let _=print_i64(m)
}}
fn main()->i64{{exercise(true);exercise(false);0}}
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
fn exercise_{helper}(first:bool)->void{{
    var n=0;var m=10;var k=20
    {{
        var left=Work.Left(Edit{{value:mut n}})
        var right=Work.Left(Edit{{value:mut m}})
        var third=Work.Right(Edit{{value:mut k}})
        var selected=if first{{mut left}}else{{mut right}}
        let output={helper}(mut selected,mut third)
        clear_ref(mut left)
        match mut third{{Work.Empty=>{{}},Work.Left(e)=>{{deref e.value=deref e.value+1}},Work.Right(e)=>{{deref e.value=deref e.value+1}}}}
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
fn main()->i64{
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
    vero::check_source(&format!("{declarations}\nfn main()->i64{{0}}")).unwrap();
    // Displaced Work owns its descriptors: current metadata may be reused, as
    // exercised above. Neither that compatibility nor whole-owner cleanup
    // identifies which original backing the result retains.
    for (body, conflicting_use) in [
        (
            "var n=0;var m=10;var left=Work.Left(Edit{value:mut n});var right=Work.Right(Edit{value:mut m});let selected=if true{mut left}else{mut right};let alias=ref deref selected;clear_ref(move selected);match alias{Work.Empty=>{0},Work.Left(e)=>{deref e.value},Work.Right(e)=>{deref e.value}}",
            "move selected",
        ),
        (
            "var n=0;var m=10;var k=20;var left=Work.Left(Edit{value:mut n});var right=Work.Left(Edit{value:mut m});var third=Work.Right(Edit{value:mut k});var selected=if true{mut left}else{mut right};let child=take_previous_ref(mut selected,mut third);let _=move left;let _=move right;let _=move third;n=1;let _=move child;0",
            "n",
        ),
        (
            "var n=0;var m=10;var k=20;var left=Work.Left(Edit{value:mut n});var right=Work.Left(Edit{value:mut m});var third=Work.Right(Edit{value:mut k});var selected=if true{mut left}else{mut right};let child=take_previous_ref(mut selected,mut third);let _=move left;let _=move right;let _=move third;k=21;let _=move child;0",
            "k",
        ),
    ] {
        let source = format!("{declarations}\nfn main()->i64{{{body}}}");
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
struct Watch[origin slot,origin data]{target:mut[slot] Pick[origin data]}
impl[origin slot,origin data] Drop for Watch[origin slot,origin data]{fn drop(self:mut Watch[origin slot,origin data])->void{match mut deref self.target{Pick.Empty=>{},Pick.Full(p)=>{deref deref p=deref deref p+1}}}}
struct Clear[origin slot,origin data]{target:mut[slot] Pick[origin data]}
impl[origin slot,origin data] Drop for Clear[origin slot,origin data]{fn drop(self:mut Clear[origin slot,origin data])->void{let old=replace(mut deref self.target,Pick.Empty);let _=move old}}
struct Observe[origin slot,origin data]{value:ref[slot] Pick[origin data]}
impl[origin slot,origin data] Drop for Observe[origin slot,origin data]{fn drop(self:mut Observe[origin slot,origin data])->void{}}
"#;

#[test]
fn referenced_payload_cleanup_checks_nested_dependencies_even_for_empty_hooks() {
    vero::check_source(&format!("{TYPES}\n{CLEANUP}\nfn main()->i64{{0}}")).unwrap();
    for (declaration, body) in [
        (
            "",
            "var n=7;var value=Pick.Full(mut n);let selected=child(mut value);{let watch=Watch{target:mut value}};read(move selected)",
        ),
        (
            "fn ghost_read()->ref[static] Pick[origin static]{ghost_read()}",
            "let observer=Observe{value:ghost_read()};0",
        ),
    ] {
        let error = vero::check_source(&format!(
            "{TYPES}\n{CLEANUP}\n{declaration}\nfn main()->i64{{{body}}}"
        ))
        .err()
        .expect("implicit cleanup retains ancestor validity and parent suspension");
        assert_eq!(error.code, "B002", "{}", error.message);
        let source = format!("{TYPES}\n{CLEANUP}\n{declaration}\nfn main()->i64{{{body}}}");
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
fn main()->i64{{
    var empty:Pick[origin static]=Pick.Empty
    {{let watch=Watch{{target:mut empty}}}}
    var n=7
    var value=Pick.Full(mut n)
    {{let watch=Watch{{target:mut value}}}}
    let _=print_i64(inspect(ref value))
    {{let clear=Clear{{target:mut value}}}}
    let _=print_i64(inspect(ref value))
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
    let binary=directory.build(include_str!("../fixtures/referenced_payloads/owning_results_keep_current_cleanup_payloads_jointly_usable.vro"),"mutable-cleanup-argument-slots");
    expect(&Command::new(binary).output().unwrap(), 0, b"1\n11\n", b"");
}

#[test]
fn native_referenced_payloads_install_and_rebind_without_retargeting_children() {
    let directory = Directory::new();
    let binary = directory.build(&format!(r#"
{TYPES}
fn increment[origin data](value:Pick[origin data])->void{{match value{{Pick.Empty=>{{}},Pick.Full(p)=>{{deref p=deref p+1}}}}}}
fn main()->i64{{
    var empty:Pick[origin static]=Pick.Empty
    let _=print_i64(read(child(mut empty)))
    let _=print_i64(inspect(ref empty))
    var n=7
    var value:Pick=Pick.Empty
    let first=install(mut value,mut n)
    increment(move first)
    let _=print_i64(inspect(ref value))
    # Exchange the whole descriptor before lending from its new owned storage.
    var old=replace(mut value,Pick.Empty)
    let old_child=child(mut old)
    increment(move old_child)
    let _=move old
    let _=print_i64(n)
    var a=1
    var b=2
    var left=Pick.Full(mut a)
    var right=Pick.Full(mut b)
    var Picks{{original:left,selected:right}}=rebind_owned(move left,move right)
    let selected=child(mut right)
    let _=print_i64(inspect(ref left))
    increment(move selected)
    let _=print_i64(inspect(ref right))
    var c=3
    var result:Result[mut i64,IoError]=Ok(mut c)
    increment(result_child(mut result))
    let _=print_i64(read(result_child(mut result)))
    var failed:Result[mut[static] i64,IoError]=Err(IoError.Read)
    let _=print_i64(read(result_child(mut failed)))
    var Picks{{original:left,selected:right}}=increment_choice(move left,move right,true)
    var Picks{{original:left,selected:right}}=increment_choice(move left,move right,false)
    let _=print_i64(inspect(ref left))
    let _=print_i64(inspect(ref right))
    # Trusted whole descriptor transfer keeps the original pointee after rebinding.
    {{
        var cursor=mut left
        let previous=replace(mut cursor,mut right)
        increment(child(move previous))
        increment(child(mut deref cursor))
    }}
    let _=print_i64(inspect(ref left))
    let _=print_i64(inspect(ref right))
    # A local owned descriptor is not continuing borrowed descriptor storage.
    var x=30
    var y=40
    {{
        var parent=mut x
        let previous=mut deref parent
        parent=mut y
        deref previous=deref previous+1
        deref parent=deref parent+2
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
