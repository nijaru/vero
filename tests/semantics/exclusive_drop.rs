use crate::support;
use std::process::Command;
use support::{Directory, expect};

const EDIT: &str = r#"
struct Edit[origin a]{value:mut[a] i64}
impl[origin a] Drop for Edit[origin a]{fn drop(self:mut Edit[origin a])->void{deref self.value=deref self.value+1}}
"#;
const PUBLISH: &str = r#"
struct Publish[origin slot,origin data]{target:mut[slot] ByteView[origin data],source:ref[data] Bytes}
fn publish[origin slot,origin data](input:Publish[origin slot,origin data]){
    deref input.target=input.source.view()
}
"#;

#[test]
fn bare_drop_receiver_uses_the_same_cleanup_and_nonpublication_contract() {
    let directory = Directory::new();
    let hook = EDIT.replace("self:mut Edit[origin a])->void", "self)");
    assert_ne!(hook, EDIT);
    let binary = directory.build(
        &format!("{hook}\nfn main() {{ var value: i64 = 0; drop(Edit {{value: mut value}}); print_i64(value).unwrap() }}"),
        "bare-drop",
    );
    expect(&Command::new(binary).output().unwrap(), 0, b"1\n", b"");
    let publishing = r#"
struct Guard[origin s, origin d] { out: mut[s] ref[d] i64, data: ref[d] i64 }
impl[origin s, origin d] Drop for Guard[origin s, origin d] {
    fn drop(self) { deref self.out = self.data }
}
"#;
    crate::rejected_at(
        publishing,
        "B005",
        "loan-bearing value in surviving storage",
        "deref self.out",
    );
    let invalid = hook.replace("drop(self)", "drop(self, extra)");
    assert_ne!(invalid, hook);
    let error = vero::check_source(&invalid)
        .err()
        .expect("Drop takes one receiver");
    assert_eq!(error.code, "T001", "{error:?}");
    assert!(
        error.message.contains("Drop requires drop(self: mut Type)"),
        "{error:?}"
    );
}

#[test]
fn native_field_cleanup_and_explicit_publication_preserve_results_across_exits() {
    let directory = Directory::new();
    let binary=directory.build(&format!(r#"
{EDIT}
{PUBLISH}
struct Read[origin a]{{value:ref[a] i64}}
impl[origin a] Drop for Read[origin a]{{fn drop(self:mut Read[origin a])->void{{let _=print_i64(deref self.value)}}}}
fn take[origin a](edit:Edit[origin a])->void{{}}
fn error()->Result[void,IoError]{{Err(IoError.Read)}}
fn fail[origin a](edit:Edit[origin a])->Result[void,IoError]{{error()?;Ok(())}}
fn unfinished[origin a](edit:Edit[origin a],value:i64)->void{{let _=print_i64(99)}}
fn number_error()->Result[i64,IoError]{{Err(IoError.Read)}}
fn abandon[origin a](value:mut[a] i64)->Result[void,IoError]{{unfinished(Edit{{value:move value}},number_error()?);Ok(())}}
fn publish_error[origin slot,origin data](input:Publish[origin slot,origin data])->Result[void,IoError]{{
    let result=error()
    publish(input)
    result?
    Ok(())
}}
fn snapshot[origin a](view:mut ByteView[origin a],source:ref[a] Bytes)->ByteView[origin a]{{
    let before=deref view
    publish(Publish{{target:mut deref view,source:source}})
    before
}}
fn main()->i64{{
    var n=0
    {{let edit=Edit{{value:mut n}};let read=Read{{value:ref deref edit.value}}}}
    let _=print_i64(n)
    take(Edit{{value:mut n}})
    let _=print_i64(n)
    match fail(Edit{{value:mut n}}){{Ok(_)=>{{}},Err(_)=>{{}}}}
    let _=print_i64(n)
    match abandon(mut n){{Ok(_)=>{{}},Err(_)=>{{}}}}
    let _=print_i64(n)
    var count=0
    loop{{let edit=Edit{{value:mut n}};count=count+1;if count<2{{continue}};break}}
    let _=print_i64(n)
    var m=10
    {{var edit=Edit{{value:mut n}};edit=Edit{{value:mut m}}}}
    let _=print_i64(n)
    let _=print_i64(m)
    let observed=deref Edit{{value:mut n}}.value
    let _=print_i64(observed)
    let _=print_i64(n)
    var a=Bytes.new()
    a.push(65).unwrap()
    var b=Bytes.new()
    b.push(66).unwrap()
    var view:ByteView=a.view()
    let before=snapshot(mut view,ref b)
    let _=print_view(before)
    let _=print_view(view)
    var after:ByteView=b"S"
    match publish_error(Publish{{target:mut after,source:ref b}}){{Ok(_)=>{{}},Err(_)=>{{}}}}
    let _=print_view(after)
    0
}}
"#),"exclusive-field-hooks");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"0\n1\n2\n3\n4\n6\n7\n11\n7\n8\nABB",
        b"",
    );
}

#[test]
fn implicit_field_cleanup_requires_supplied_unsuspended_referents() {
    for body in [
        "var n=0;{let edit=Edit{value:mut n}};n",
        "var n=0;{let edit=Edit{value:mut n};let relocated=move edit};n",
        "var n=0;let _=deref Edit{value:mut n}.value;n",
    ] {
        vero::check_source(&format!("{EDIT}\nfn main()->i64{{{body}}}")).unwrap();
    }
    let read = r#"
struct Read[origin a]{value:ref[a] i64}
impl[origin a] Drop for Read[origin a]{fn drop(self:mut Read[origin a])->void{let _=print_i64(deref self.value)}}
"#;
    // The child's implicit last use occurs before the parent's cleanup.
    vero::check_source(&format!("{EDIT}\n{read}\nfn main()->i64{{var n=0;{{let edit=Edit{{value:mut n}};let read=Read{{value:ref deref edit.value}}}};n}}")).unwrap();
    for body in [
        "var n=0;let edit=Edit{value:mut n};n",
        "var n=0;let result={let edit=Edit{value:mut n};ref deref edit.value};deref result",
    ] {
        let error = vero::check_source(&format!("{EDIT}\nfn main()->i64{{{body}}}"))
            .err()
            .unwrap();
        assert_eq!(error.code, "B002", "{body}: {}", error.message);
    }
    let preparations = r#"
impl[origin a] Edit[origin a]{fn read(self:ref Edit[origin a])->i64{deref self.value}}
fn take_later[origin a](edit:Edit[origin a],value:i64)->void{}
fn add(a:i64,b:i64)->i64{a+b}
"#;
    for expression in [
        "take_later(Edit{value:mut n},n)",
        "let _=add(Edit{value:mut n}.read(),n)",
    ] {
        let error = vero::check_source(&format!(
            "{EDIT}\n{preparations}\nfn main()->i64{{var n=0;{expression};0}}"
        ))
        .err()
        .unwrap();
        assert_eq!(error.code, "B002", "{expression}: {}", error.message);
    }
    vero::check_source(&format!(
        "{EDIT}\n{preparations}\nfn main()->i64{{var n=0;let _=Edit{{value:mut n}}.read();n}}"
    ))
    .unwrap();
    let ghost = format!(
        "{EDIT}\nfn ghost()->Edit[origin static]{{ghost()}}\nfn main()->i64{{let edit=ghost();0}}"
    );
    // Cleanup is conditional on ghost returning; do not execute this program.
    vero::check_source(&ghost).unwrap();
    let grow = r#"
struct Read[origin a]{value:ByteView[origin a]}
impl[origin a] Drop for Read[origin a]{fn drop(self:mut Read[origin a])->void{}}
struct Grow[origin a]{value:mut[a] Bytes}
impl[origin a] Drop for Grow[origin a]{fn drop(self:mut Grow[origin a])->void{self.value.push(66).unwrap()}}
fn main()->i64{
    var data=Bytes.new()
    var read=Read{value:b"S"}
    let grow=Grow{value:mut data}
    read=Read{value:grow.value.view()}
    0
}
"#;
    // Reverse declaration order would destroy the parent before a child whose
    // only remaining use is another destructor. Owning the parent is no repair.
    assert_eq!(vero::check_source(grow).err().unwrap().code, "B002");
}

#[test]
fn full_expression_cleanup_observes_newly_stored_child_demand() {
    for body in [
        "var n=0;let p=ref deref Edit{value:mut n}.value;deref p",
        "var n=0;let p:ref i64=ref deref Edit{value:mut n}.value;deref p",
        "var n=0;let p=mut deref Edit{value:mut n}.value;deref p",
        "var n=0;var p=ref n;p=ref deref Edit{value:mut n}.value;deref p",
        "var n=0;var spare=0;var p=mut spare;p=mut deref Edit{value:mut n}.value;deref p",
    ] {
        let error = vero::check_source(&format!("{EDIT}\nfn main()->i64{{{body}}}"))
            .err()
            .unwrap();
        assert_eq!(error.code, "B002", "{body}: {}", error.message);
    }
    // No continuation demand means the child is no longer used; last use is
    // still distinct from lexical descriptor destruction.
    vero::check_source(&format!(
        "{EDIT}\nfn main()->i64{{var n=0;let p=ref deref Edit{{value:mut n}}.value;n}}"
    ))
    .unwrap();
}

#[test]
fn explicit_publication_requires_valid_surviving_caller_slots() {
    vero::check_source(&format!("{PUBLISH}\nfn main()->i64{{let source=Bytes.new();var view:ByteView=b\"S\";publish(Publish{{target:mut view,source:ref source}});i64.from(view.len())}}")).unwrap();
    let bad = format!(
        "{PUBLISH}\nfn main()->i64{{var view:ByteView=b\"S\";{{let source=Bytes.new();publish(Publish{{target:mut view,source:ref source}})}};i64.from(view.len())}}"
    );
    assert_eq!(vero::check_source(&bad).err().unwrap().code, "B003");
    let immutable = format!(
        "{PUBLISH}\nfn main()->i64{{let source=Bytes.new();let view=b\"S\";publish(Publish{{target:mut view,source:ref source}});0}}"
    );
    assert_eq!(vero::check_source(&immutable).err().unwrap().code, "B004");
    let taken = format!(
        "{PUBLISH}\nfn bad[origin a](view:mut ByteView[origin a],source:Bytes)->void{{publish(Publish{{target:mut deref view,source:ref source}})}}\nfn main()->i64{{0}}"
    );
    assert_eq!(vero::check_source(&taken).err().unwrap().code, "B003");
    // Consuming the carrier does not shorten the life of the destination slot.
    let temporary = format!(
        "{PUBLISH}\nfn main()->i64{{var view:ByteView=b\"S\";publish(Publish{{target:mut view,source:ref Bytes.new()}});i64.from(view.len())}}"
    );
    let error = vero::check_source(&temporary).err().unwrap();
    assert_eq!(error.code, "B003");
    assert!(
        error
            .message
            .contains("writable storage cannot retain a temporary owner"),
        "{}",
        error.message
    );
}

#[test]
fn field_cleanup_accepts_independent_exclusive_and_shared_collection_routes() {
    let inner = "struct Inner[origin a]{value:mut[a] i64}\nstruct Inspect[origin a,origin b]{inner:ref[a] Inner[origin b]}";
    let read = format!(
        "{inner}\nimpl[origin a,origin b] Drop for Inspect[origin a,origin b]{{fn drop(self:mut Inspect[origin a,origin b])->void{{let _=print_i64(deref self.inner.value)}}}}\nfn main()->i64{{var n=0;let inner=Inner{{value:mut n}};let inspect=Inspect{{inner:ref inner}};0}}"
    );
    vero::check_source(&read).unwrap();
    let write = format!(
        "{inner}\nimpl[origin a,origin b] Drop for Inspect[origin a,origin b]{{fn drop(self:mut Inspect[origin a,origin b])->void{{deref self.inner.value=1}}}}\nfn main()->i64{{0}}"
    );
    assert_eq!(vero::check_source(&write).err().unwrap().code, "B004");
    for declarations in [
        "struct R[origin a,origin b]{value:mut[a] List[ByteView[origin b]]}\nimpl[origin a,origin b] Drop for R[origin a,origin b]{fn drop(self:mut R[origin a,origin b])->void{}}",
        "struct R[origin a,origin b]{value:mut[a] i64,shared:ref[b] List[ByteView[origin b]]}\nimpl[origin a,origin b] Drop for R[origin a,origin b]{fn drop(self:mut R[origin a,origin b])->void{}}",
    ] {
        vero::check_source(&format!("{declarations}\nfn main()->i64{{0}}"))
            .unwrap_or_else(|error| panic!("{declarations}\n{error:?}"));
    }
}

const COLLECTION_FIELDS: &str = r#"
struct Mixed[origin a]{counter:mut[a] i64,views:List[ref[a] i64]}
impl[origin a] Drop for Mixed[origin a]{
    fn drop(self:mut Mixed[origin a])->void{
        deref self.counter=deref self.counter+i64.from(self.views.len())
        let _=print_i64(deref self.views[0])
    }
}
"#;

const PUBLISH_ROWS: &str = r#"
struct Rows[origin slot,origin data]{views:mut[slot] List[ref[data] i64]}
impl[origin slot,origin data] Rows[origin slot,origin data] where origin data:slot {
    fn duplicate(self:Self) {
        self.views.try_push(self.views[0]).unwrap()
    }
}
"#;

const COLLECTION_NATIVE: &str = r#"
fn discard[T](value:T)->void{}
fn main()->i64{
    let first=7
    let second=9
    var counter=0
    {
        var views:List[ref i64]=List[_].new()
        views.try_push(ref first).unwrap()
        views.try_push(ref second).unwrap()
        let mixed=Mixed{counter:mut counter,views:views}
    }
    let _=print_i64(counter)
    {
        var views:List[ref i64]=List[_].new()
        views.try_push(ref second).unwrap()
        discard(Mixed{counter:mut counter,views:views})
    }
    let _=print_i64(counter)
    var views:List[ref i64]=List[_].new()
    views.try_push(ref first).unwrap()
    Rows{views:mut views}.duplicate()
    let _=print_i64(i64.from(views.len()))
    let _=print_i64(deref views[1])
    0
}
"#;

#[test]
fn native_drop_keeps_independent_dependencies_and_explicit_append_works() {
    let directory = Directory::new();
    let binary = directory.build(
        &format!("{COLLECTION_FIELDS}{PUBLISH_ROWS}{COLLECTION_NATIVE}"),
        "mixed-collection-drop",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"7\n2\n9\n3\n2\n7\n",
        b"",
    );
}

#[test]
fn drop_cannot_append_a_loan_to_a_surviving_list() {
    let source = PUBLISH_ROWS
        .replace("] Rows[", "] Drop for Rows[")
        .replace("fn duplicate(self:Self)", "fn drop(self:mut Self)");
    for (body, call) in [
        (
            "self.views.push(self.views[0])",
            "self.views.push(self.views[0])",
        ),
        (
            "self.views.try_push(self.views[0]).unwrap()",
            "self.views.try_push(self.views[0]).unwrap()",
        ),
        (
            "List[ref[data] i64].push(self.views, self.views[0])",
            "List[ref[data] i64].push(self.views, self.views[0])",
        ),
        (
            "let item = self.views[0]\n        let destination = mut deref self.views\n        destination.try_push(item).unwrap()",
            "destination.try_push(item)",
        ),
    ] {
        let source = source.replace("self.views.try_push(self.views[0]).unwrap()", body);
        crate::rejected_at(
            &format!("{source}\nfn main() {{}}"),
            "B005",
            "loan-bearing value in surviving storage",
            call,
        );
    }
}

#[test]
fn drop_cannot_assign_descriptors_to_surviving_slots() {
    for (fields, body, target) in [
        (
            "out:mut[s] ref[d] i64,data:ref[d] i64",
            "deref self.out=self.data",
            "deref self.out",
        ),
        (
            "out:mut[s] Slots[origin d],data:ref[d] i64",
            "self.out.item=self.data",
            "self.out.item",
        ),
        (
            "out:mut[s] Slots[origin d],data:ref[d] i64",
            "let alias=mut self.out.item;deref alias=self.data",
            "deref alias",
        ),
        (
            "out:mut[s] ref[d] i64,inner:ref[d] i64,data:ref[d] i64,external:bool",
            "let chosen=if self.external{mut deref self.out}else{mut self.inner};deref chosen=self.data",
            "deref chosen",
        ),
        (
            "out:mut[s] mut[d] i64,source:Result[mut[d] i64,void]",
            "match replace(mut self.source,Err(())){Ok(value)=>{deref self.out=value},Err(_)=>{}}",
            "deref self.out",
        ),
        (
            "out:mut[s] ByteView[origin d],data:ByteView[origin d]",
            "deref self.out=self.data",
            "deref self.out",
        ),
    ] {
        let source = format!(
            r#"
struct Slots[origin d]{{item:ref[d] i64}}
struct Guard[origin s,origin d]{{{fields}}}
impl[origin s,origin d] Drop for Guard[origin s,origin d]{{fn drop(self:mut Self){{{body}}}}}
fn main(){{}}
"#
        );
        let error = vero::check_source(&source)
            .err()
            .unwrap_or_else(|| panic!("accepted {body}"));
        assert_eq!(error.code, "B005", "{body}: {error:?}");
        let start = source.rfind(target).unwrap();
        assert_eq!(
            error.span.start..error.span.end,
            start..start + target.len()
        );
    }
}

#[test]
fn drop_can_assign_descriptors_in_dying_and_local_storage() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/drop/descriptor_assignment.vro"),
        "drop-local-assignment",
    );
    expect(&Command::new(binary).output().unwrap(), 0, b"14\n", b"");
}

#[test]
fn drop_cannot_assign_borrowing_aggregates_or_opaque_values_to_surviving_slots() {
    for (source, target) in [
        (
            r#"
struct Row[origin d]{item:ref[d] i64}
struct Guard[origin s,origin d]{out:mut[s] Row[origin d],data:ref[d] i64}
impl[origin s,origin d] Drop for Guard[origin s,origin d]{
    fn drop(self:mut Self){deref self.out=Row{item:self.data}}
}
fn main(){}
"#,
            "deref self.out",
        ),
        (
            r#"
struct Pool[T]{free:Result[T,i64]}
struct AutoReturn[origin s,T]{pool:mut[s] Pool[T],item:Result[T,i64]}
impl[origin s,T] Drop for AutoReturn[origin s,T]{
    fn drop(self:mut Self){self.pool.free=replace(mut self.item,Err(0))}
}
fn main(){}
"#,
            "self.pool.free",
        ),
        (
            r#"
struct Guard[origin s,T]{out:mut[s] T,item:Result[T,void]}
impl[origin s,T] Drop for Guard[origin s,T]{
    fn drop(self:mut Self){
        match replace(mut self.item,Err(())){Ok(value)=>{deref self.out=value},Err(_)=>{}}
    }
}
fn main(){}
"#,
            "deref self.out",
        ),
    ] {
        let error = vero::check_source(source)
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert_eq!(error.code, "B005", "{error:?}");
        assert_eq!(
            error.message,
            "Drop cannot install a loan-bearing value in surviving storage"
        );
        let start = source.rfind(target).unwrap();
        assert_eq!(
            error.span.start..error.span.end,
            start..start + target.len()
        );
    }
}

#[test]
fn drop_can_assign_aggregates_in_dying_local_and_borrow_free_storage() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/drop/aggregate_assignment.vro"),
        "drop-aggregate-assignment",
    );
    expect(&Command::new(binary).output().unwrap(), 0, b"1\n1\n", b"");
}

const CLEANUP_SLOTS: &str = include_str!("../fixtures/drop/cleanup_slot_effects.vro");

#[test]
fn cleanup_observes_caller_slots_without_inventing_new_suppliers() {
    for (source, expected) in [
        (CLEANUP_SLOTS, b"2\n5\n2\n7\n19\n7\n".as_slice()),
        (
            include_str!("../fixtures/drop/cleanup_family_slot_effects.vro"),
            b"2\n1\n3\n1\n2\n2\n7\n".as_slice(),
        ),
    ] {
        let directory = Directory::new();
        let binary = directory.build(source, "cleanup-slot-effects");
        expect(&Command::new(binary).output().unwrap(), 0, expected, b"");
    }
}

#[test]
fn scheduled_cleanup_and_real_caller_slot_writes_still_retain_loans() {
    for (before, after, assignment) in [
        (
            "    }\n    alternate = 7\n    print_i64(deref untouched)?",
            "        alternate = 7\n    }\n    print_i64(deref untouched)?",
            "alternate = 7",
        ),
        (
            "    print_i64(deref historical)?",
            "    alternate = 9\n    print_i64(deref historical)?",
            "alternate = 9",
        ),
    ] {
        let source = CLEANUP_SLOTS.replacen(before, after, 1);
        let error = vero::check_source(&source)
            .err()
            .unwrap_or_else(|| panic!("accepted {assignment}"));
        assert_eq!(error.code, "B002", "{error:?}");
        let start = source.find(assignment).unwrap();
        assert_eq!(
            error.span.start..error.span.end,
            start..start + "alternate".len()
        );
    }
}

const HIDDEN_CLEANUP: &str = include_str!("../fixtures/drop/cleanup_hidden_actuals.vro");

#[test]
fn hidden_actual_cleanup_does_not_publish_but_can_change_surviving_shape() {
    let directory = Directory::new();
    let binary = directory.build(HIDDEN_CLEANUP, "cleanup-hidden-actuals");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"2\n5\n1\n2\n7\n19\n1\n8\n",
        b"",
    );
}

#[test]
fn pending_hidden_cleanup_and_ordinary_callback_publication_retain_loans() {
    for (before, after, assignment) in [
        (
            "    }\n    alternate = 7\n    print_i64(deref slot)?",
            "        alternate = 7\n    }\n    print_i64(deref slot)?",
            "alternate = 7",
        ),
        (
            "    print_i64(deref history)?",
            "    alternate = 11\n    print_i64(deref history)?",
            "alternate = 11",
        ),
    ] {
        let source = HIDDEN_CLEANUP.replacen(before, after, 1);
        let error = vero::check_source(&source)
            .err()
            .unwrap_or_else(|| panic!("accepted {assignment}"));
        assert_eq!(error.code, "B002", "{error:?}");
        let start = source.find(assignment).unwrap();
        assert_eq!(
            error.span.start..error.span.end,
            start..start + "alternate".len()
        );
    }
}

const CLEANUP_SHAPES: &str = include_str!("../fixtures/drop/cleanup_address_shapes.vro");
const CLEANUP_MEMBERS: &str = include_str!("../fixtures/drop/cleanup_absent_members.vro");

#[test]
fn empty_and_present_cleanup_members_have_distinct_native_effects() {
    let directory = Directory::new();
    let binary = directory.build(CLEANUP_MEMBERS, "cleanup-absent-members");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"0\n1\n1\n0\n",
        b"",
    );
}

#[test]
fn selected_cleanup_addresses_still_change_shape_and_invalidate_old_order() {
    let directory = Directory::new();
    let binary = directory.build(CLEANUP_SHAPES, "cleanup-address-shapes");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n1\n2\n7\n13\n1\n2\n1\n9\n11\n",
        b"",
    );
    let source = CLEANUP_SHAPES.replace("    drop(left)\n", "    drop(left)\n    first = 17\n");
    let error = vero::check_source(&source)
        .err()
        .expect("the hook may already have popped the tail, leaving the first backing live");
    assert_eq!(error.code, "B002", "{error:?}");
    let start = source.find("first = 17").unwrap();
    assert_eq!(
        error.span.start..error.span.end,
        start..start + "first".len()
    );
}

#[test]
fn cleanup_does_not_treat_a_suspended_receiver_or_possible_member_as_absent() {
    let suspended = CLEANUP_SHAPES
        .replacen("    {\n        let items =", "    let held = {\n        let items =", 1)
        .replacen(
            "visits: mut visits}\n    }\n    print_i64(visits)?",
            "visits: mut visits}\n        ref deref owner.items\n    }\n    print_i64(i64.from(held.len()))?\n    print_i64(visits)?",
            1,
        );
    let possible = CLEANUP_MEMBERS.replace(
        "        let _ = forwarded",
        "        let _ = items.len()\n        let _ = forwarded",
    );
    let held_start = suspended.find("let held = {").unwrap() + "let held = ".len();
    let held_end = suspended
        .find("\n    print_i64(i64.from(held.len()))?")
        .unwrap();
    let possible_start = possible.find("items.len()").unwrap();
    for (source, span) in [
        (suspended, held_start..held_end),
        (
            possible,
            possible_start..possible_start + "items.len()".len(),
        ),
    ] {
        let error = vero::check_source(&source)
            .err()
            .unwrap_or_else(|| panic!("accepted unready cleanup: {source}"));
        assert_eq!(error.code, "B002", "{error:?}");
        assert_eq!(error.span.start..error.span.end, span);
    }
}

const DROP_CALL_HELPERS: &str = r#"
struct Port[origin s,origin d]{slot:mut[s] ref[d] i64}
fn assign[origin d](slot:mut ref[d] i64,data:ref[d] i64){deref slot=data}
fn install[origin s,origin d](port:Port[origin s,origin d],data:ref[d] i64){assign(port.slot,data)}
fn observe[origin d](slot:mut ref[d] i64){}
fn stop[origin d](slot:mut ref[d] i64)->never{loop{}}
fn inspect[T](slot:mut T){}
fn discard[T](owner:T){}
"#;

fn assert_drop_call_blocked(source: &str, call: &str) {
    let error = vero::check_source(source)
        .err()
        .unwrap_or_else(|| panic!("accepted {call}"));
    assert_eq!(error.code, "B005", "{call}: {error:?}");
    assert_eq!(
        error.message,
        "Drop call cannot expose surviving writable storage that may hold loans"
    );
    let start = source.rfind(call).unwrap();
    assert_eq!(error.span.start..error.span.end, start..start + call.len());
}

#[test]
fn drop_calls_cannot_expose_surviving_writable_loan_slots() {
    for (fields, setup, call) in [
        (
            "port:mut[s] ref[d] i64,data:ref[d] i64",
            "",
            "assign(mut deref self.port,self.data)",
        ),
        ("port:mut[s] ref[d] i64", "", "observe(mut deref self.port)"),
        (
            "port:mut[s] ref[d] i64",
            "let callback:fnptr(mut ref[d] i64)->void=observe;",
            "callback(mut deref self.port)",
        ),
        (
            "port:mut[s] ref[d] i64,data:ref[d] i64",
            "",
            "install(Port{slot:mut deref self.port},self.data)",
        ),
        ("port:Port[origin s,origin d]", "", "inspect(mut self.port)"),
        ("port:mut[s] ref[d] i64", "", "stop(mut deref self.port)"),
    ] {
        let source = format!(
            r#"
{DROP_CALL_HELPERS}
struct Guard[origin s,origin d]{{{fields}}}
impl[origin s,origin d] Drop for Guard[origin s,origin d]{{fn drop(self:mut Self){{{setup}{call}}}}}
fn main(){{}}
"#
        );
        assert_drop_call_blocked(&source, call);
    }

    // A terminal operand never invokes the enclosing call. Its own cleanup
    // and effects are still checked normally.
    vero::check_source(&format!(
        r#"
{DROP_CALL_HELPERS}
struct Guard[origin s,origin d]{{port:mut[s] ref[d] i64}}
impl[origin s,origin d] Drop for Guard[origin s,origin d]{{fn drop(self:mut Self){{assign(mut deref self.port,loop{{}})}}}}
fn main(){{}}
"#
    ))
    .unwrap();
}

#[test]
fn drop_calls_require_a_bound_on_opaque_writable_reach() {
    for (header, body, call) in [
        (
            "struct Guard[T]{value:T};impl[T] Drop for Guard[T]",
            "inspect(mut self.value)",
            "inspect(mut self.value)",
        ),
        (
            "struct Guard[T]{value:Result[T,void]};impl[T] Drop for Guard[T]",
            "match replace(mut self.value,Err(())){Ok(value)=>{discard(value)},Err(_)=>{}}",
            "discard(value)",
        ),
        (
            "struct Guard[T:Copy,origin s]{port:mut[s] T};impl[T:Copy,origin s] Drop for Guard[T,origin s]",
            "inspect(mut deref self.port)",
            "inspect(mut deref self.port)",
        ),
    ] {
        let source = format!(
            "{DROP_CALL_HELPERS}\n{header}{{fn drop(self:mut Self){{{body}}}}}\nfn main(){{}}"
        );
        assert_drop_call_blocked(&source, call);
    }
}

#[test]
fn drop_calls_can_use_dying_local_shared_and_borrow_free_storage() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/drop/transitive_calls.vro"),
        "drop-safe-call-reach",
    );
    expect(&Command::new(binary).output().unwrap(), 0, b"17\n19\n", b"");
}

#[test]
fn drop_cannot_exchange_loan_bearing_surviving_slots() {
    for (body, destination) in [
        ("drop(replace(self.target, self.source))", "self.target"),
        (
            "drop(replace[ref[data] i64](self.target, self.source))",
            "self.target",
        ),
        ("swap(self.target, mut self.source)", "self.target"),
        ("swap(mut self.source, self.target)", "self.target"),
        (
            "let slot = mut deref self.target; drop(replace(slot, self.source))",
            "slot, self.source",
        ),
    ] {
        let source = format!(
            r#"
struct Publish[origin slot, origin data] {{
    source: ref[data] i64,
    target: mut[slot] ref[data] i64,
}}
impl[origin slot, origin data] Drop for Publish[origin slot, origin data] {{
    fn drop(self: mut Self) {{ {body} }}
}}
fn main() {{}}
"#,
        );
        crate::rejected_at(
            &source,
            "B005",
            "loan-bearing value in surviving storage",
            destination,
        );
    }
}

#[test]
fn drop_can_exchange_dying_and_borrow_free_storage() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/drop/initialized_exchange.vro"),
        "drop-exchange",
    );
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");
}

#[test]
fn drop_can_append_inside_its_owner_and_to_a_borrow_free_external_list() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
struct Append[origin data,origin sink] {
    payload: List[ref[data] i64],
    value: ref[data] i64,
    sink: mut[sink] List[i64],
}

impl[origin data,origin sink] Drop for Append[origin data,origin sink] {
    fn drop(self: mut Self) {
        self.payload.try_push(self.value).unwrap()
        var scratch = List[_].new()
        scratch.push(self.value)
        self.sink.push(deref self.payload[0] + deref scratch[0])
    }
}

fn main() {
    let value: i64 = 23
    var sink = List[_].new()
    { let task = Append {payload: List[_].new(), value: ref value, sink: mut sink} }
    assert(sink.len() == 1 and sink[0] == 46)
}
"#,
        "local-drop-appends",
    );
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");
}

#[test]
fn mixed_cleanup_retains_exclusive_and_shared_member_dependencies() {
    for changed in ["counter", "item"] {
        let source = format!(
            r#"
{COLLECTION_FIELDS}
fn main()->i64{{
    var counter=0
    var item=7
    var views:List[ref i64]=List[_].new()
    views.try_push(ref item).unwrap()
    let mixed=Mixed{{counter:mut counter,views:views}}
    {changed}=9
    0
}}
"#
        );
        let error = vero::check_source(&source)
            .err()
            .expect("Drop still uses both independent dependency routes");
        assert_eq!(error.code, "B002", "{changed}: {error:?}");
    }
}

#[test]
fn published_field_descriptors_keep_the_backing_owner_borrowed() {
    let declarations = r#"
struct Carrier[origin slot,origin data] {
    target:mut[slot] ByteView[origin data],
    item:ByteView[origin data],
}
fn publish[origin slot,origin data](var carrier:Carrier[origin slot,origin data]){
    deref carrier.target=replace(mut carrier.item,b"")
}
"#;
    let directory = Directory::new();
    let binary = directory.build(
        &format!(
            r#"
{declarations}
fn main()->Result[i64,IoError]{{
    var data=Bytes.new()
    data.push(65).unwrap()
    var target:ByteView=b"S"
    publish(Carrier{{target:mut target,item:data.view()}})
    print_view(target)?
    Ok(0)
}}
"#
        ),
        "published-field-descriptor",
    );
    expect(&Command::new(binary).output().unwrap(), 0, b"A", b"");
    for body in [
        "var data=Bytes.new();data.push(65).unwrap();var target:ByteView=b\"S\";publish(Carrier{target:mut target,item:data.view()});let moved=move data;i64.from(target.len())",
        "var data=Bytes.new();data.push(65).unwrap();var target:ByteView=b\"S\";publish(Carrier{target:mut target,item:data.view()});data.push(66).unwrap();i64.from(target.len())",
    ] {
        let error = vero::check_source(&format!("{declarations}\nfn main()->i64{{{body}}}"))
            .err()
            .unwrap_or_else(|| panic!("accepted {body}"));
        assert_eq!(error.code, "B002", "{body}: {}", error.message);
    }
}
