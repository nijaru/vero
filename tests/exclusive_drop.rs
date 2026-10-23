mod support;
use std::process::Command;
use support::{Directory, expect};

const EDIT: &str = r#"
struct Edit['a]{value:&'a mut I64}
impl['a] Drop for Edit['a]{fn drop(self:&mut Edit['a])->Unit{*self.value=*self.value+1}}
"#;
const PUBLISH: &str = r#"
struct Publish['slot,'data]{target:&'slot mut ByteView['data],source:&'data Bytes}
impl['slot,'data] Drop for Publish['slot,'data]{
    fn drop(self:&mut Publish['slot,'data])->Unit{*self.target=self.source.view()}
}
"#;

#[test]
fn native_field_hooks_mutate_referents_and_preserve_slot_results_across_exits() {
    let directory = Directory::new();
    let binary=directory.build(&format!(r#"
{EDIT}
{PUBLISH}
struct Read['a]{{value:&'a I64}}
impl['a] Drop for Read['a]{{fn drop(self:&mut Read['a])->Unit{{let _=print_i64(*self.value)}}}}
fn take['a](edit:Edit['a])->Unit{{}}
fn error()->Result[Unit,IoError]{{Err(IoError.Read)}}
fn fail['a](edit:Edit['a])->Result[Unit,IoError]{{error()?;Ok(())}}
fn unfinished['a](edit:Edit['a],value:I64)->Unit{{let _=print_i64(99)}}
fn number_error()->Result[I64,IoError]{{Err(IoError.Read)}}
fn abandon['a](value:&'a mut I64)->Result[Unit,IoError]{{unfinished(Edit{{value:move value}},number_error()?);Ok(())}}
fn publish_error['slot,'data](publish:Publish['slot,'data])->Result[Unit,IoError]{{error()?;Ok(())}}
fn snapshot['a](view:&mut ByteView['a],source:&'a Bytes)->ByteView['a]{{
    let before=*view
    let publish=Publish{{target:&mut *view,source:source}}
    before
}}
fn main()->I64{{
    var n=0
    {{let edit=Edit{{value:&mut n}};let read=Read{{value:&*edit.value}}}}
    let _=print_i64(n)
    take(Edit{{value:&mut n}})
    let _=print_i64(n)
    match fail(Edit{{value:&mut n}}){{Ok(_)=>{{}},Err(_)=>{{}}}}
    let _=print_i64(n)
    match abandon(&mut n){{Ok(_)=>{{}},Err(_)=>{{}}}}
    let _=print_i64(n)
    var count=0
    loop{{let edit=Edit{{value:&mut n}};count=count+1;if count<2{{continue}};break}}
    let _=print_i64(n)
    var m=10
    {{var edit=Edit{{value:&mut n}};edit=Edit{{value:&mut m}}}}
    let _=print_i64(n)
    let _=print_i64(m)
    let observed=*Edit{{value:&mut n}}.value
    let _=print_i64(observed)
    let _=print_i64(n)
    var a=bytes()
    a.push(65)
    var b=bytes()
    b.push(66)
    var view:ByteView=a.view()
    let before=snapshot(&mut view,&b)
    let _=print_view(before)
    let _=print_view(view)
    var after:ByteView=b"S"
    match publish_error(Publish{{target:&mut after,source:&b}}){{Ok(_)=>{{}},Err(_)=>{{}}}}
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
        "var n=0;{let edit=Edit{value:&mut n}};n",
        "var n=0;{let edit=Edit{value:&mut n};let relocated=move edit};n",
        "var n=0;let _=*Edit{value:&mut n}.value;n",
    ] {
        vero::check_source(&format!("{EDIT}\nfn main()->I64{{{body}}}")).unwrap();
    }
    let read = r#"
struct Read['a]{value:&'a I64}
impl['a] Drop for Read['a]{fn drop(self:&mut Read['a])->Unit{let _=print_i64(*self.value)}}
"#;
    // The child's implicit last use occurs before the parent's cleanup.
    vero::check_source(&format!("{EDIT}\n{read}\nfn main()->I64{{var n=0;{{let edit=Edit{{value:&mut n}};let read=Read{{value:&*edit.value}}}};n}}")).unwrap();
    for body in [
        "var n=0;let edit=Edit{value:&mut n};n",
        "var n=0;let result={let edit=Edit{value:&mut n};&*edit.value};*result",
    ] {
        let error = vero::check_source(&format!("{EDIT}\nfn main()->I64{{{body}}}"))
            .err()
            .unwrap();
        assert_eq!(error.code, "B002", "{body}: {}", error.message);
    }
    let preparations = r#"
impl['a] Edit['a]{fn read(self:&Edit['a])->I64{*self.value}}
fn take_later['a](edit:Edit['a],value:I64)->Unit{}
fn add(a:I64,b:I64)->I64{a+b}
"#;
    for expression in [
        "take_later(Edit{value:&mut n},n)",
        "let _=add(Edit{value:&mut n}.read(),n)",
    ] {
        let error = vero::check_source(&format!(
            "{EDIT}\n{preparations}\nfn main()->I64{{var n=0;{expression};0}}"
        ))
        .err()
        .unwrap();
        assert_eq!(error.code, "B002", "{expression}: {}", error.message);
    }
    vero::check_source(&format!(
        "{EDIT}\n{preparations}\nfn main()->I64{{var n=0;let _=Edit{{value:&mut n}}.read();n}}"
    ))
    .unwrap();
    let ghost = format!(
        "{EDIT}\nfn ghost()->Edit['static]{{ghost()}}\nfn main()->I64{{let edit=ghost();0}}"
    );
    assert_eq!(vero::check_source(&ghost).err().unwrap().code, "B002");
    let grow = r#"
struct Read['a]{value:ByteView['a]}
impl['a] Drop for Read['a]{fn drop(self:&mut Read['a])->Unit{}}
struct Grow['a]{value:&'a mut Bytes}
impl['a] Drop for Grow['a]{fn drop(self:&mut Grow['a])->Unit{self.value.push(66)}}
fn main()->I64{
    var data=bytes()
    var read=Read{value:b"S"}
    let grow=Grow{value:&mut data}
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
        "var n=0;let p=&*Edit{value:&mut n}.value;*p",
        "var n=0;let p:&I64=&*Edit{value:&mut n}.value;*p",
        "var n=0;let p=&mut *Edit{value:&mut n}.value;*p",
        "var n=0;var p=&n;p=&*Edit{value:&mut n}.value;*p",
        "var n=0;var spare=0;var p=&mut spare;p=&mut *Edit{value:&mut n}.value;*p",
    ] {
        let error = vero::check_source(&format!("{EDIT}\nfn main()->I64{{{body}}}"))
            .err()
            .unwrap();
        assert_eq!(error.code, "B002", "{body}: {}", error.message);
    }
    // No continuation demand means the child is no longer used; last use is
    // still distinct from lexical descriptor destruction.
    vero::check_source(&format!(
        "{EDIT}\nfn main()->I64{{var n=0;let p=&*Edit{{value:&mut n}}.value;n}}"
    ))
    .unwrap();
}

#[test]
fn destructor_writes_keep_surviving_caller_slots_valid() {
    vero::check_source(&format!("{PUBLISH}\nfn main()->I64{{let source=bytes();var view:ByteView=b\"S\";{{let publish=Publish{{target:&mut view,source:&source}}}};I64.from(view.len())}}")).unwrap();
    let bad = format!(
        "{PUBLISH}\nfn main()->I64{{var view:ByteView=b\"S\";{{let source=bytes();let publish=Publish{{target:&mut view,source:&source}}}};I64.from(view.len())}}"
    );
    assert_eq!(vero::check_source(&bad).err().unwrap().code, "B003");
    let immutable = format!(
        "{PUBLISH}\nfn main()->I64{{let source=bytes();let view=b\"S\";let publish=Publish{{target:&mut view,source:&source}};0}}"
    );
    assert_eq!(vero::check_source(&immutable).err().unwrap().code, "B004");
    let taken = format!(
        "{PUBLISH}\nfn bad['a](view:&mut ByteView['a],source:Bytes)->Unit{{let publish=Publish{{target:&mut *view,source:&source}}}}\nfn main()->I64{{0}}"
    );
    assert_eq!(vero::check_source(&taken).err().unwrap().code, "B003");
    // Immediate disposal shortens the guard's storage, not the caller slot
    // reached by its hook. A temporary supplier still cannot escape there.
    let temporary = format!(
        "{PUBLISH}\nfn main()->I64{{var view:ByteView=b\"S\";let _=Publish{{target:&mut view,source:&bytes()}};I64.from(view.len())}}"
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
fn field_cleanup_distinguishes_shared_collections_from_exclusive_elements() {
    let inner = "struct Inner['a]{value:&'a mut I64}\nstruct Inspect['a,'b]{inner:&'a Inner['b]}";
    let read = format!(
        "{inner}\nimpl['a,'b] Drop for Inspect['a,'b]{{fn drop(self:&mut Inspect['a,'b])->Unit{{let _=print_i64(*self.inner.value)}}}}\nfn main()->I64{{var n=0;let inner=Inner{{value:&mut n}};let inspect=Inspect{{inner:&inner}};0}}"
    );
    vero::check_source(&read).unwrap();
    let write = format!(
        "{inner}\nimpl['a,'b] Drop for Inspect['a,'b]{{fn drop(self:&mut Inspect['a,'b])->Unit{{*self.inner.value=1}}}}\nfn main()->I64{{0}}"
    );
    assert_eq!(vero::check_source(&write).err().unwrap().code, "B004");
    for declarations in [
        "struct R['a,'b]{value:&'a mut List[ByteView['b]]}\nimpl['a,'b] Drop for R['a,'b]{fn drop(self:&mut R['a,'b])->Unit{}}",
        "struct R['a,'b]{value:&'a mut I64,shared:&'b List[ByteView['b]]}\nimpl['a,'b] Drop for R['a,'b]{fn drop(self:&mut R['a,'b])->Unit{}}",
    ] {
        vero::check_source(&format!("{declarations}\nfn main()->I64{{0}}"))
            .unwrap_or_else(|error| panic!("{declarations}\n{error:?}"));
    }
    let error = vero::check_source(&format!(
        "{EDIT}\nstruct E['a]{{items:List[Edit['a]]}}\nfn main()->I64{{0}}"
    ))
    .err()
    .expect("an actual exclusive dependency below Element remains unsupported");
    assert_eq!(error.code, "T010");
    assert!(error.message.contains("through collection elements"));
}

const COLLECTION_FIELDS: &str = r#"
struct Mixed['a]{counter:&'a mut I64,views:List[&'a I64]}
impl['a] Drop for Mixed['a]{
    fn drop(self:&mut Mixed['a])->Unit{
        *self.counter=*self.counter+I64.from(self.views.len())
        let _=print_i64(*self.views.at(0))
    }
}
struct Rows['slot,'data]{views:&'slot mut List[&'data I64]}
impl['slot,'data] Drop for Rows['slot,'data]{
    fn drop(self:&mut Rows['slot,'data])->Unit{
        self.views.push(self.views.at(0))
    }
}
"#;

const COLLECTION_NATIVE: &str = r#"
fn discard[T](value:T)->Unit{}
fn main()->I64{
    let first=7
    let second=9
    var counter=0
    {
        var views:List[&I64]=list()
        views.push(&first)
        views.push(&second)
        let mixed=Mixed{counter:&mut counter,views:views}
    }
    let _=print_i64(counter)
    {
        var views:List[&I64]=list()
        views.push(&second)
        discard(Mixed{counter:&mut counter,views:views})
    }
    let _=print_i64(counter)
    var views:List[&I64]=list()
    views.push(&first)
    {let rows=Rows{views:&mut views}}
    let _=print_i64(I64.from(views.len()))
    let _=print_i64(*views.at(1))
    0
}
"#;

#[test]
fn native_drop_separates_shared_collection_and_exclusive_reference_routes() {
    let directory = Directory::new();
    let binary = directory.build(
        &format!("{COLLECTION_FIELDS}{COLLECTION_NATIVE}"),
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
fn mixed_cleanup_retains_exclusive_and_shared_member_dependencies() {
    for changed in ["counter", "item"] {
        let source = format!(
            r#"
{COLLECTION_FIELDS}
fn main()->I64{{
    var counter=0
    var item=7
    var views:List[&I64]=list()
    views.push(&item)
    let mixed=Mixed{{counter:&mut counter,views:views}}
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
struct Carrier['slot,'data] {
    target:&'slot mut ByteView['data],
    item:ByteView['data],
}
impl['slot,'data] Drop for Carrier['slot,'data]{
    fn drop(self:&mut Carrier['slot,'data])->Unit{
        *self.target=replace(&mut self.item,b"")
    }
}
"#;
    let directory = Directory::new();
    let binary = directory.build(
        &format!(
            r#"
{declarations}
fn main()->Result[I64,IoError]{{
    var data=bytes()
    data.push(65)
    var target:ByteView=b"S"
    {{let carrier=Carrier{{target:&mut target,item:data.view()}}}}
    print_view(target)?
    Ok(0)
}}
"#
        ),
        "published-field-descriptor",
    );
    expect(&Command::new(binary).output().unwrap(), 0, b"A", b"");
    for body in [
        "var data=bytes();data.push(65);var target:ByteView=b\"S\";{let carrier=Carrier{target:&mut target,item:data.view()}};let moved=move data;I64.from(target.len())",
        "var data=bytes();data.push(65);var target:ByteView=b\"S\";{let carrier=Carrier{target:&mut target,item:data.view()}};data.push(66);I64.from(target.len())",
    ] {
        let error = vero::check_source(&format!("{declarations}\nfn main()->I64{{{body}}}"))
            .err()
            .unwrap_or_else(|| panic!("accepted {body}"));
        assert_eq!(error.code, "B002", "{body}: {}", error.message);
    }
}
