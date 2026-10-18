mod support;
#[path = "support/trap.rs"]
mod trap;
use std::process::Command;
use support::{Directory, expect};

#[test]
fn scalar_results_keep_pending_receivers_until_their_actual_cleanup_region() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
struct R{n:I64}
impl R{fn value(self:&R)->I64{self.n}}
impl Drop for R{fn drop(self:&mut R)->Unit{let _=print_i64(self.n)}}
fn combine(a:I64,b:I64)->I64{let _=print_i64(30);a+b}
fn take(r:R)->I64{r.n}
fn main()->Result[I64,IoError]{
    print_i64(combine(R{n:1}.value(),{let r=R{n:2};3}))?
    print_i64(take(R{n:3}))?
    var count=0
    while (R{n:5}.value()==5)&&count<1{count=count+1}
    print_i64(count)?
    Ok(0)
}
"#,
        "pending-receivers",
    );
    // The full expression includes print_i64: the scalar 4 is printed before
    // the earlier receiver's Drop. The nested block's local 2 exits first.
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"2\n30\n4\n1\n3\n3\n5\n5\n1\n",
        b"",
    );
}

const LOG: &str = r#"
struct Log { n:I64 }
impl Drop for Log {
    fn drop(self:&mut Log)->Unit{let _=print_i64(self.n);self.n=99}
}
"#;

#[test]
fn owned_branch_results_transfer_before_their_source_regions_are_cleaned() {
    let directory = Directory::new();
    let source = format!(
        r#"
{LOG}
enum Envelope{{Full(Log),Empty}}
fn block_result()->Log{{{{let guard=Log{{n:1}};Log{{n:2}}}}}}
fn main()->Result[I64,IoError]{{
    let returned=block_result()
    let branch=if true{{let guard=Log{{n:3}};Log{{n:4}}}}else{{Log{{n:9}}}}
    let looped=loop{{let guard=Log{{n:5}};break Log{{n:6}}}}
    let matched=match move Envelope.Full(Log{{n:7}}){{
        Envelope.Full(p)=>{{let guard=Log{{n:8}};move p}},
        Envelope.Empty=>{{Log{{n:9}}}}
    }}
    print_i64(({{let guard=Log{{n:10}};Log{{n:11}}}}).n)?
    Ok(0)
}}
"#
    );
    let binary = directory.build(&source, "owned-branch-results");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n3\n5\n8\n10\n11\n11\n7\n6\n4\n2\n",
        b"",
    );
}

#[test]
fn normal_results_survive_lexical_and_pattern_cleanup() {
    let directory = Directory::new();
    let source = format!(
        r#"
{LOG}
struct Token['a,'b] where 'a:'b {{n:I64}}
impl['x,'y] Drop for Token['y,'x] {{
    fn drop(self:&mut Token['y,'x])->Unit{{let _=print_i64(self.n)}}
}}
enum Envelope['a,'b] where 'a:'b {{Full(Token['a,'b]),Empty}}
fn inspect['a,'b](envelope:Envelope['a,'b])->I64 where 'a:'b {{
    match move envelope {{
        Envelope.Full(item)=>{{let guard=Log{{n:2}};42}},
        Envelope.Empty=>{{0}}
    }}
}}
fn copied['a](slot:&mut &'a I64)->&'a I64 {{
    let guard=Log{{n:3}}
    *slot
}}
struct Pair['a] {{first:&'a mut I64,second:&'a mut I64}}
fn relocated['a](pair:Pair['a])->Pair['a] {{
    let guard=Log{{n:4}}
    move pair
}}
struct Pending['a] {{guard:Log,reference:&'a Bytes}}
impl['a] Pending['a] {{
    fn value(self:&Pending['a])->I64{{I64.from(self.reference.len())}}
}}
fn add(a:I64,b:I64)->I64{{a+b}}
fn main()->Result[I64,IoError] {{
    print_i64(inspect(Envelope['static,'static].Full(Token['static,'static]{{n:1}})))?
    var a=10
    var b=20
    var slot=&a
    let result=copied(&mut slot)
    print_i64(*result)?
    let pair=relocated(Pair{{first:&mut a,second:&mut b}})
    *pair.first=11
    *pair.second=22
    print_i64(a+b)?
    var owner=bytes()
    owner.push(65)
    print_i64(add(Pending{{guard:Log{{n:5}},reference:&owner}}.value(),{{let taken=move owner;0}}))?
    Ok(0)
}}
"#
    );
    let binary = directory.build(&source, "normal-result-cleanup");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"2\n1\n42\n3\n10\n4\n33\n1\n5\n",
        b"",
    );
}

#[test]
fn abandoned_calls_release_only_the_crossed_address_reservations() {
    let directory = Directory::new();
    let source = format!(
        r#"
{LOG}
fn unfinished(r:&mut Log,n:I64)->Unit{{}}
fn fail()->Result[I64,IoError]{{Err(IoError.Read)}}
fn returned()->Log{{
    var r=Log{{n:1}}
    unfinished(&mut r,{{let inner=Log{{n:2}};return Log{{n:3}}}})
}}
fn propagated()->Result[I64,IoError]{{
    var r=Log{{n:4}}
    unfinished(&mut r,{{let inner=Log{{n:5}};fail()?}})
    Ok(99)
}}
fn main()->Result[I64,IoError]{{
    {{let result=returned();print_i64(result.n)?}}
    match propagated(){{Ok(_)=>{{}},Err(_)=>{{print_i64(0)?}}}}
    var outer=Log{{n:6}}
    unfinished(&mut outer,{{
        let result=loop{{
            var inner=Log{{n:7}}
            unfinished(&mut inner,{{break Log{{n:8}}}})
        }}
        print_i64(result.n)?
        0
    }})
    var count=0
    loop{{
        var inner=Log{{n:9}}
        count=count+1
        unfinished(&mut inner,{{if count<2{{continue}};break}})
    }}
    Ok(0)
}}
"#
    );
    let binary = directory.build(&source, "abandoned-reservations");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"2\n1\n3\n3\n5\n4\n0\n7\n8\n8\n9\n9\n6\n",
        b"",
    );
}

#[test]
fn abandoned_mixed_operands_keep_only_actual_cleanup_owners() {
    let directory = Directory::new();
    let source = format!(
        r#"
{LOG}
fn unfinished(borrowed:&Log,owned:Log,n:I64)->Unit{{let _=print_i64(999)}}
fn interrupted()->Unit{{
    let caller=Log{{n:1}}
    unfinished(&caller,Log{{n:2}},{{let inner=Log{{n:3}};return}})
}}
fn main()->I64{{interrupted();0}}
"#
    );
    let binary = directory.build(&source, "mixed-abandoned-operands");
    // The terminal block exits first, followed by the acquired operand and
    // caller owner. The borrowed operand adds no owner; the callee never runs.
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"3\n2\n1\n",
        b"",
    );
}

#[test]
fn unused_unmarked_expressions_acquire_and_destroy_owners_once() {
    let directory = Directory::new();
    let binary = directory.build(
        &format!(
            r#"
{LOG}
fn make()->Log{{Log{{n:7}}}}
fn fail()->Result[Unit,I64]{{Err(99)}}
fn early()->Result[Unit,I64]{{Log{{n:8}};fail()?;Ok(())}}
fn main()->I64{{
    Log{{n:1}};
    let _=print_i64(90)
    let local=Log{{n:2}}
    local;
    let _=print_i64(91)
    {{Log{{n:3}};}};
    if true{{Log{{n:4}}}}else{{Log{{n:5}}}};
    let _=print_i64(92)
    loop{{break Log{{n:6}}}};
    let _=print_i64(93)
    make();
    let _=print_i64(94)
    match early(){{Ok(_)=>{{}},Err(n)=>{{let _=print_i64(n)}}}}
    var items:List[Log]=list()
    items.push(Log{{n:10}})
    items.push(Log{{n:11}})
    items;
    let _=print_i64(95)
    0
}}
"#
        ),
        "unused-owned-expressions",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n90\n2\n91\n3\n4\n92\n6\n93\n7\n94\n8\n99\n10\n11\n95\n",
        b"",
    );
}

#[test]
fn unused_expressions_keep_acquisition_and_cleanup_permission_checks() {
    // Releasing an unmarked affine descriptor ends its actual loan; it never
    // destroys the referent or leaves an invisible owner until lexical exit.
    vero::check_source("fn main()->I64{var n=0;let parent=&mut n;parent;n=2;n}").unwrap();
    for (body, code) in [
        ("let local=Log{n:1};local;local.n", "B001"),
        ("let local=Log{n:1};let view=&local;local;view.n", "B002"),
    ] {
        let error = vero::check_source(&format!("{LOG}\nfn main()->I64{{{body}}}"))
            .err()
            .unwrap();
        assert_eq!(error.code, code, "{body}: {}", error.message);
    }
    let read = format!("{LOG}\nfn ignore(local:&Log)->Unit{{*local;}}\nfn main()->I64{{0}}");
    assert_eq!(vero::check_source(&read).err().unwrap().code, "B001");
    let generic = "fn ignore[T](value:T)->Unit{value;}\nfn main()->I64{0}";
    let program = vero::check_source(generic).unwrap();
    assert_eq!(program.warnings().len(), 1);
    assert_eq!(program.warnings()[0].code, "W001");
}

const VIEW_GUARD: &str = r#"
struct ViewGuard['a]{view:ByteView['a]}
impl['a] Drop for ViewGuard['a]{
    fn drop(self:&mut ViewGuard['a])->Unit{let _=print_u64(U64.from(self.view.at(0)))}
}
"#;

#[test]
fn conditional_owners_retain_cleanup_loans_on_every_initialized_path() {
    for (wrapper, branch, access) in [
        (false, "if first{let _=guard}else{}", "let _=data"),
        (false, "if first{let _=guard}else{}", "data.push(66)"),
        (
            false,
            "match (if first{Branch.First}else{Branch.Second}){Branch.First=>{let _=guard},Branch.Second=>{}}",
            "let _=data",
        ),
        (false, "while first{let _=guard;break}", "let _=data"),
        (
            false,
            "loop{if first{let _=guard;break}else{break}}",
            "let _=data",
        ),
        (true, "if first{let _=guard}else{}", "let _=data"),
    ] {
        let guard = if wrapper {
            "Outer{inner:ViewGuard{view:data.view()}}"
        } else {
            "ViewGuard{view:data.view()}"
        };
        let source = format!(
            "{VIEW_GUARD}\nstruct Outer['a]{{inner:ViewGuard['a]}}\nenum Branch{{First,Second}}\nfn exercise(first:Bool)->Unit{{var data=bytes();data.push(65);let guard={guard};{branch};{access}}}\nfn main()->I64{{exercise(false);0}}"
        );
        let error = vero::check_source(&source)
            .err()
            .expect("a possibly initialized destructor still retains its borrowed data");
        assert_eq!(error.code, "B002", "{branch}: {error:?}");
        assert_eq!(error.span.start, source.rfind("data").unwrap(), "{error:?}");
    }
}

#[test]
fn conditional_moves_do_not_make_source_reads_available() {
    let source = "fn exercise(first:Bool)->U64{var data=bytes();if first{let _=data}else{};data.len()}\nfn main()->I64{0}";
    let error = vero::check_source(source).err().unwrap();
    assert_eq!(error.code, "B001", "{error:?}");
    assert_eq!(error.span.start, source.rfind("data").unwrap());
}

#[test]
fn native_conditional_cleanup_and_replacement_destroy_only_initialized_owners() {
    let directory = Directory::new();
    let binary = directory.build(
        &format!(r#"
{LOG}
{VIEW_GUARD}
fn observe(first:Bool)->Unit{{
    var data=bytes();data.push(65)
    let guard=ViewGuard{{view:data.view()}}
    if first{{let _=guard}}else{{}}
    let _=print_i64(9)
}}
fn replace_conditional(first:Bool)->Unit{{
    var value=Log{{n:1}}
    if first{{let _=value}}else{{}}
    value=Log{{n:2}}
    let _=print_i64(value.n)
}}
fn main()->I64{{observe(true);observe(false);replace_conditional(true);replace_conditional(false);0}}
"#),
        "conditional-initialization",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"65\n9\n9\n65\n1\n2\n2\n1\n2\n2\n",
        b"",
    );
}

#[test]
fn drop_headers_freeze_affinity_and_reject_unsupported_cleanup_obligations() {
    for body in [
        "let l=Log{n:1};0",
        "Log{n:1};0",
        "var l=Log{n:1};let old=replace(&mut l,Log{n:2});0",
        "let l=Log{n:1};let other=move l;0",
    ] {
        vero::check_source(&format!("{LOG}\nfn main()->I64{{{body}}}")).unwrap();
    }
    for (body, code) in [
        ("let l=Log{n:1};let other=l;l.n+other.n", "B001"),
        ("let l=Log{n:1};l.drop(unknown);0", "T001"),
        ("Log.drop(unknown);0", "T001"),
        ("let Log{n}=Log{n:1};n", "B001"),
        (
            "let l=Log{n:1};let p=&l;let old=replace(&mut l,Log{n:2});p.n",
            "B004",
        ),
    ] {
        let error = vero::check_source(&format!("{LOG}\nfn main()->I64{{{body}}}"))
            .err()
            .unwrap();
        assert_eq!(error.code, code, "{body}: {}", error.message);
    }
    for (declarations, code) in [
        ("impl Drop for Log {fn drop(self:&mut Log)->Unit{}}", "N001"),
        ("impl Log {fn drop(self:Log)->Unit{}}", "N001"),
        ("struct C{item:Log}\nfn bad(c:&C)->C{*c}", "B001"),
        ("enum E{One(Log)}\nfn bad(e:&E)->E{*e}", "B001"),
    ] {
        assert_eq!(
            vero::check_source(&format!("{LOG}\n{declarations}\nfn main()->I64{{0}}"))
                .err()
                .unwrap()
                .code,
            code,
            "{declarations}"
        );
    }
}

#[test]
fn drop_hooks_require_exclusive_descriptors_and_complete_nominal_coverage() {
    // The hook owns its descriptor; only extracting the dying referent is
    // forbidden. Local descriptor writability is not a different contract.
    vero::check_source("struct R{n:I64}\nimpl Drop for R{fn drop(var self:&mut R)->Unit{let descriptor=self;descriptor.n=1}}\nfn main()->I64{0}").unwrap();
    for (declarations, code) in [
        ("struct R{n:I64}\nimpl Drop for R{}", "T001"),
        (
            "struct R{n:I64}\nimpl Drop for R{fn other(self:&mut R)->Unit{}}",
            "T001",
        ),
        (
            "struct R{n:I64}\nimpl Drop for R{fn drop(self:R)->Unit{}}",
            "T001",
        ),
        (
            "struct R{n:I64}\nimpl Drop for R{fn drop(self:&R)->Unit{}}",
            "T001",
        ),
        (
            "struct R{n:I64}\nimpl Drop for R{fn drop(self:&mut R)->I64{0}}",
            "T001",
        ),
        (
            "struct R{n:I64}\nimpl Drop for R{fn drop['extra](self:&mut R)->Unit{}}",
            "T001",
        ),
        (
            "struct R{n:I64}\nimpl Drop for R{fn drop(self:&mut R)->Unit{let moved=move *self}}",
            "B001",
        ),
        (
            "struct R{b:Bytes}\nimpl Drop for R{fn drop(self:&mut R)->Unit{let moved=move self.b}}",
            "B001",
        ),
        (
            "enum R{A(I64),B}\nimpl Drop for R{fn drop(self:&mut R)->Unit{}}\nfn consume(r:R)->I64{match move r{R.A(n)=>{n},R.B=>{0}}}",
            "B001",
        ),
        (
            "struct R['a]{n:I64}\nimpl Drop for R['static]{fn drop(self:&mut R['static])->Unit{}}",
            "T001",
        ),
        (
            "struct R['a,'b]{n:I64}\nimpl['a,'b] Drop for R['a,'a]{fn drop(self:&mut R['a,'a])->Unit{}}",
            "T001",
        ),
        (
            "struct R['a]{n:I64}\nimpl['a] Drop for R['a] where 'a:'static {fn drop(self:&mut R['a])->Unit{}}",
            "T001",
        ),
        (
            "struct R['a]{p:&'a mut I64,v:List[ByteView['a]]}\nimpl['a] Drop for R['a]{fn drop(self:&mut R['a])->Unit{}}",
            "T010",
        ),
    ] {
        let error = vero::check_source(&format!("{declarations}\nfn main()->I64{{0}}"))
            .err()
            .unwrap_or_else(|| panic!("accepted {declarations}"));
        assert_eq!(error.code, code, "{declarations}: {}", error.message);
    }
    vero::check_source("struct R['a] where 'a:'static {n:I64}\nimpl['x] Drop for R['x]{fn drop(self:&mut R['x])->Unit{}}\nfn main()->I64{let r=R['static]{n:3};0}").unwrap();
    // Distinct rigid phantom origins must instantiate the Drop function's
    // permuted binder order, rather than using the nominal argument order.
    vero::check_source(
        r#"
struct R['a,'b] where 'a:'b {n:I64}
impl['x,'y] Drop for R['y,'x]{fn drop(self:&mut R['y,'x])->Unit{}}
fn check['a,'b](a:&'a I64,b:&'b I64)->I64 where 'a:'b {
    let r:R['a,'b]=R{n:3}
    0
}
fn main()->I64{0}
"#,
    )
    .unwrap();
}

#[test]
fn retired_drop_parameter_modes_reject_at_the_source_boundary() {
    for header in ["move self:R", "mut self:&mut R"] {
        let source = format!(
            "struct R{{n:I64}}\nimpl Drop for R{{fn drop({header})->Unit{{}}}}\nfn main()->I64{{0}}"
        );
        let error = vero::check_source(&source)
            .err()
            .expect("retired parameter syntax accepted");
        assert_eq!(error.code, "parse", "{source}: {}", error.message);
    }
}

#[test]
fn native_drop_uses_existing_regions_transfers_and_field_order() {
    let directory = Directory::new();
    let binary=directory.build(&format!(r#"{LOG}
struct Parent{{a:Log,b:Log}}
impl Drop for Parent{{fn drop(self:&mut Parent)->Unit{{let _=print_i64(0);let old=replace(&mut self.a,Log{{n:13}})}}}}
fn take(a:Log,b:Log)->Unit{{let local=Log{{n:3}}}}
enum Choice{{Item(Log),None}}
impl Drop for Choice{{fn drop(self:&mut Choice)->Unit{{let _=print_i64(14)}}}}
struct Zero{{}}
impl Drop for Zero{{fn drop(self:&mut Zero)->Unit{{let _=print_i64(16)}}}}
fn main()->I64{{
    {{let outer=Log{{n:4}};take(Log{{n:1}},{{let inner=Log{{n:5}};Log{{n:2}}}})}}
    {{let _=Log{{n:6}};var first=Log{{n:7}};var second=Log{{n:8}};second=Log{{n:9}};let old=replace(&mut second,Log{{n:10}});swap(&mut first,&mut second)}}
    {{let parent=Parent{{b:Log{{n:12}},a:Log{{n:11}}}}}}
    {{let one=Choice.Item(Log{{n:15}});let empty=Choice.None}}
    {{var zeros:List[Zero]=list();zeros.push(Zero{{}});zeros.push(Zero{{}})}}
    0
}}
"#),"order");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"5\n3\n2\n1\n4\n6\n8\n9\n7\n10\n0\n11\n13\n12\n14\n14\n15\n16\n16\n",
        b"",
    );
}

#[test]
fn replacement_destroys_initialized_caller_subtrees_without_owning_the_slot() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
struct Item['a,'b] where 'a:'b {n:I64}
impl['x,'y] Drop for Item['y,'x] {
    fn drop(self:&mut Item['y,'x])->Unit{let _=print_i64(self.n)}
}
struct Wrapper['a,'b] where 'a:'b {items:List[Item['a,'b]]}
impl['x,'y] Drop for Wrapper['y,'x] {
    fn drop(self:&mut Wrapper['y,'x])->Unit{let _=print_i64(100)}
}
fn clear['a,'b](slot:&mut List[Item['a,'b]])->Unit where 'a:'b {*slot=list()}
fn reset['a,'b](slot:&mut Wrapper['a,'b])->Unit where 'a:'b {
    *slot=Wrapper{items:list()}
}
fn main()->I64 {
    var wrapper:Wrapper['static,'static]=Wrapper{items:list()}
    wrapper.items.push(Item{n:1})
    wrapper.items.push(Item{n:2})
    clear(&mut wrapper.items)
    wrapper.items.push(Item{n:3})
    reset(&mut wrapper)
    var old:Item['static,'static]=Item{n:4}
    let moved=move old
    old=Item{n:5}
    old=Item{n:6}
    0
}
"#,
        "replacement-subtrees",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n2\n100\n3\n5\n4\n6\n100\n",
        b"",
    );
}

#[test]
fn native_drop_crosses_errors_jumps_and_runtime_callbacks_with_context() {
    let directory = Directory::new();
    directory.write("resource.vro",r#"
pub struct Resource{n:I64}
impl Resource{pub fn new(n:I64)->Resource{Resource{n:n}}}
impl Drop for Resource{fn drop(self:&mut Resource)->Unit{let _=print_i64(self.n)}}
pub struct Context{n:I64}
impl Context{pub fn new()->Context{Context{n:0}}}
impl Drop for Context{fn drop(self:&mut Context)->Unit{match argument(1){Ok(b)=>{let _=print_view(b.view())},Err(_)=>{let _=print_view(b"missing")}}}}
"#);
    let binary = directory.build(
        r#"
import "resource.vro" as r
fn fail()->Result[I64,IoError]{let l=r.Resource.new(1);Err(IoError.Read)}
fn prepare(a:r.Resource,b:I64)->Unit{}
fn early()->Result[I64,IoError]{prepare(r.Resource.new(2),fail()?);Ok(0)}
fn returned()->r.Resource{let a=r.Resource.new(3);return move a}
fn main()->I64{
    match early(){Ok(_)=>{},Err(_)=>{let _=print_view(b"E")}}
    {let a=returned()}
    var count=0
    loop{let l=r.Resource.new(4);count=count+1;if count==1{continue};break}
    'outer: loop{let l=r.Resource.new(5);loop{let inner=r.Resource.new(6);break 'outer}}
    {var ls:List[r.Resource]=list();ls.push(r.Resource.new(7));ls.push(r.Resource.new(8))}
    {var ls:List[r.Context]=list();ls.push(r.Context.new());ls.push(r.Context.new())}
    0
}
"#,
        "edges",
    );
    expect(
        &Command::new(binary).arg("X").output().unwrap(),
        0,
        b"1\n2\nE3\n4\n4\n6\n5\n7\n8\nXX",
        b"",
    );
    let foreign=directory.write("foreign.vro","import \"resource.vro\" as r\nimpl Drop for r.Resource{fn drop(self:&mut r.Resource)->Unit{}}\nfn main()->I64{0}");
    assert!(vero::compile(&foreign).err().unwrap().contains("N003"));
    let explicit = directory.write(
        "explicit.vro",
        "import \"resource.vro\" as r\nfn main()->I64{r.Resource.new(1).drop(unknown);0}",
    );
    assert!(
        vero::compile(&explicit)
            .err()
            .unwrap()
            .contains("Drop cannot be called explicitly")
    );
}

#[test]
fn traps_in_drop_do_not_unwind_or_destroy_later_owners() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
struct R{n:I64}
impl Drop for R{fn drop(self:&mut R)->Unit{let _=print_i64(self.n);var zero=0;let _=1/zero}}
fn main()->I64{let earlier=R{n:1};let later=R{n:2};0}
"#,
        "trap",
    );
    expect(
        &Command::new(&binary).output().unwrap(),
        70,
        b"2\n",
        trap::message(
            &binary.with_extension("vro"),
            "1/zero",
            "integer arithmetic overflow or zero divisor",
        )
        .as_bytes(),
    );
}
