use crate::support;
use crate::support::trap;
use std::process::Command;
use support::{Directory, expect};

#[test]
fn scalar_results_keep_pending_receivers_until_their_actual_cleanup_region() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/drop/scalar_results_keep_pending_receivers_until_their_actual_cleanup_region.vro"),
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
struct Log { n:i64 }
impl Drop for Log {
    fn drop(self:mut Log)->void{let _=print_i64(self.n);self.n=99}
}
"#;

#[test]
fn consuming_drop_runs_the_hook_and_releases_its_descriptor_before_continuing() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
struct Ticket[origin a] { counter: mut[a] i64 }
impl [origin a] Drop for Ticket[origin a] {
    fn drop(self: mut Ticket[origin a]) {
        deref self.counter = deref self.counter + 1
        let _ = print_i64(deref self.counter)
    }
}
fn dispose[T](value: T) { drop(value) }
fn main() -> i64 {
    var counter = 0
    let ticket = Ticket { counter: mut counter }
    dispose(ticket)
    let _ = print_i64(counter + 10)
    drop(Ticket { counter: mut counter })
    counter - 2
}
"#,
        "consuming-drop",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n11\n2\n",
        b"",
    );
}

#[test]
fn consuming_drop_is_shadowable_and_does_not_make_the_hook_callable() {
    vero::check_source("fn drop(n:i64)->i64{n+1}\nfn main()->i64{drop(1)-2}").unwrap();
    for body in [
        "var log=Log{n:0};log.drop();0",
        "var log=Log{n:0};Log.drop(mut log);0",
        "let hook:fnptr(mut Log)->void=Log.drop;0",
    ] {
        let error = vero::check_source(&format!("{LOG}\nfn main()->i64{{{body}}}"))
            .err()
            .expect("the source cannot access a cleanup hook");
        assert_eq!(error.code, "T001", "{body}: {}", error.message);
        assert!(error.message.contains("Drop cannot be called explicitly"));
    }
    let error = vero::check_source(&format!(
        "{LOG}\nfn main()->i64{{let log=Log{{n:1}};drop(log);log.n}}"
    ))
    .err()
    .unwrap();
    assert_eq!(error.code, "B001", "{}", error.message);
}

#[test]
fn owned_branch_results_transfer_before_their_source_regions_are_cleaned() {
    let directory = Directory::new();
    let source = format!(
        r#"
{LOG}
enum Envelope{{Full(Log),Empty}}
fn block_result()->Log{{{{let guard=Log{{n:1}};Log{{n:2}}}}}}
fn main()->Result[i64,IoError]{{
    let returned=block_result()
    let branch=if true{{let guard=Log{{n:3}};Log{{n:4}}}}else{{Log{{n:9}}}}
    let looped=loop{{let guard=Log{{n:5}};break Log{{n:6}}}}
    let matched=match Envelope.Full(Log{{n:7}}){{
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
struct Token[origin a,origin b] where origin a:b {{n:i64}}
impl[origin x,origin y] Drop for Token[origin y,origin x] {{
    fn drop(self:mut Token[origin y,origin x])->void{{let _=print_i64(self.n)}}
}}
enum Envelope[origin a,origin b] where origin a:b {{Full(Token[origin a,origin b]),Empty}}
fn inspect[origin a,origin b](envelope:Envelope[origin a,origin b])->i64 where origin a:b {{
    match envelope {{
        Envelope.Full(item)=>{{let guard=Log{{n:2}};42}},
        Envelope.Empty=>{{0}}
    }}
}}
fn copied[origin a](slot:mut ref[a] i64)->ref[a] i64 {{
    let guard=Log{{n:3}}
    deref slot
}}
struct Pair[origin a] {{first:mut[a] i64,second:mut[a] i64}}
fn relocated[origin a](pair:Pair[origin a])->Pair[origin a] {{
    let guard=Log{{n:4}}
    move pair
}}
struct Pending[origin a] {{guard:Log,reference:ref[a] Bytes}}
impl[origin a] Pending[origin a] {{
    fn value(self:ref Pending[origin a])->i64{{i64.from(self.reference.len())}}
}}
fn add(a:i64,b:i64)->i64{{a+b}}
fn main()->Result[i64,IoError] {{
    print_i64(inspect(Envelope[origin static,origin static].Full(Token[origin static,origin static]{{n:1}})))?
    var a=10
    var b=20
    var slot=ref a
    let result=copied(mut slot)
    print_i64(deref result)?
    let pair=relocated(Pair{{first:mut a,second:mut b}})
    deref pair.first=11
    deref pair.second=22
    print_i64(a+b)?
    var owner=Bytes.new()
    owner.push(65).unwrap()
    print_i64(add(Pending{{guard:Log{{n:5}},reference:ref owner}}.value(),{{let taken=move owner;0}}))?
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
fn unfinished(r:mut Log,n:i64)->void{{}}
fn fail()->Result[i64,IoError]{{Err(IoError.Read)}}
fn returned()->Log{{
    var r=Log{{n:1}}
    unfinished(mut r,{{let inner=Log{{n:2}};return Log{{n:3}}}})
}}
fn propagated()->Result[i64,IoError]{{
    var r=Log{{n:4}}
    unfinished(mut r,{{let inner=Log{{n:5}};fail()?}})
    Ok(99)
}}
fn main()->Result[i64,IoError]{{
    {{let result=returned();print_i64(result.n)?}}
    match propagated(){{Ok(_)=>{{}},Err(_)=>{{print_i64(0)?}}}}
    var outer=Log{{n:6}}
    unfinished(mut outer,{{
        let result=loop{{
            var inner=Log{{n:7}}
            unfinished(mut inner,{{break Log{{n:8}}}})
        }}
        print_i64(result.n)?
        0
    }})
    var count=0
    loop{{
        var inner=Log{{n:9}}
        count=count+1
        unfinished(mut inner,{{if count<2{{continue}};break}})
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
fn unfinished(borrowed:ref Log,owned:Log,n:i64)->void{{let _=print_i64(999)}}
fn interrupted()->void{{
    let caller=Log{{n:1}}
    unfinished(ref caller,Log{{n:2}},{{let inner=Log{{n:3}};return}})
}}
fn main()->i64{{interrupted();0}}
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
fn fail()->Result[void,i64]{{Err(99)}}
fn early()->Result[void,i64]{{Log{{n:8}};fail()?;Ok(())}}
fn main()->i64{{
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
    var items:List[Log]=List[_].new()
    items.try_push(Log{{n:10}}).unwrap()
    items.try_push(Log{{n:11}}).unwrap()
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
    vero::check_source("fn main()->i64{var n=0;let parent=mut n;parent;n=2;n}").unwrap();
    for (body, code) in [
        ("let local=Log{n:1};local;local.n", "B001"),
        ("let local=Log{n:1};let view=ref local;local;view.n", "B002"),
    ] {
        let error = vero::check_source(&format!("{LOG}\nfn main()->i64{{{body}}}"))
            .err()
            .unwrap();
        assert_eq!(error.code, code, "{body}: {}", error.message);
    }
    let read =
        format!("{LOG}\nfn ignore(local:ref Log)->void{{deref local;}}\nfn main()->i64{{0}}");
    assert_eq!(vero::check_source(&read).err().unwrap().code, "B001");
    let generic = "fn ignore[T](value:T)->void{value;}\nfn main()->i64{0}";
    let program = vero::check_source(generic).unwrap();
    assert_eq!(program.warnings().len(), 1);
    assert_eq!(program.warnings()[0].code, "W001");
}

const VIEW_GUARD: &str = r#"
struct ViewGuard[origin a]{view:ByteView[origin a]}
impl[origin a] Drop for ViewGuard[origin a]{
    fn drop(self:mut ViewGuard[origin a])->void{let _=print_u64(u64.from(self.view.at(0)))}
}
"#;

#[test]
fn conditional_owners_retain_cleanup_loans_on_every_initialized_path() {
    for (wrapper, branch, access) in [
        (false, "if first{let _=guard}else{}", "let _=data"),
        (
            false,
            "if first{let _=guard}else{}",
            "data.push(66).unwrap()",
        ),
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
            "{VIEW_GUARD}\nstruct Outer[origin a]{{inner:ViewGuard[origin a]}}\nenum Branch{{First,Second}}\nfn exercise(first:bool)->void{{var data=Bytes.new();data.push(65).unwrap();let guard={guard};{branch};{access}}}\nfn main()->i64{{exercise(false);0}}"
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
    let source = "fn exercise(first:bool)->int{var data=Bytes.new();if first{let _=data}else{};data.len()}\nfn main()->i64{0}";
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
fn observe(first:bool)->void{{
    var data=Bytes.new();data.push(65).unwrap()
    let guard=ViewGuard{{view:data.view()}}
    if first{{let _=guard}}else{{}}
    let _=print_i64(9)
}}
fn replace_conditional(first:bool)->void{{
    var value=Log{{n:1}}
    if first{{let _=value}}else{{}}
    value=Log{{n:2}}
    let _=print_i64(value.n)
}}
fn main()->i64{{observe(true);observe(false);replace_conditional(true);replace_conditional(false);0}}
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
        "var l=Log{n:1};let old=replace(mut l,Log{n:2});0",
        "let l=Log{n:1};let other=move l;0",
        "let Log{n}=Log{n:1};n",
    ] {
        vero::check_source(&format!("{LOG}\nfn main()->i64{{{body}}}")).unwrap();
    }
    for (body, code) in [
        ("let l=Log{n:1};let other=l;l.n+other.n", "B001"),
        ("let l=Log{n:1};l.drop(unknown);0", "T001"),
        ("Log.drop(unknown);0", "T001"),
        (
            "let l=Log{n:1};let p=ref l;let old=replace(mut l,Log{n:2});p.n",
            "B004",
        ),
    ] {
        let error = vero::check_source(&format!("{LOG}\nfn main()->i64{{{body}}}"))
            .err()
            .unwrap();
        assert_eq!(error.code, code, "{body}: {}", error.message);
    }
    for (declarations, code) in [
        ("impl Drop for Log {fn drop(self:mut Log)->void{}}", "N001"),
        ("impl Log {fn drop(self:Log)->void{}}", "N001"),
        ("struct C{item:Log}\nfn bad(c:ref C)->C{deref c}", "B001"),
        ("enum E{One(Log)}\nfn bad(e:ref E)->E{deref e}", "B001"),
    ] {
        assert_eq!(
            vero::check_source(&format!("{LOG}\n{declarations}\nfn main()->i64{{0}}"))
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
    vero::check_source("struct R{n:i64}\nimpl Drop for R{fn drop(var self:mut R)->void{let descriptor=self;descriptor.n=1}}\nfn main()->i64{0}").unwrap();
    for (declarations, code) in [
        ("struct R{n:i64}\nimpl Drop for R{}", "T001"),
        (
            "struct R{n:i64}\nimpl Drop for R{fn other(self:mut R)->void{}}",
            "T001",
        ),
        (
            "struct R{n:i64}\nimpl Drop for R{fn drop(self:R)->void{}}",
            "T001",
        ),
        (
            "struct R{n:i64}\nimpl Drop for R{fn drop(self:ref R)->void{}}",
            "T001",
        ),
        (
            "struct R{n:i64}\nimpl Drop for R{fn drop(self:mut R)->i64{0}}",
            "T001",
        ),
        (
            "struct R{n:i64}\nimpl Drop for R{fn drop[origin extra](self:mut R)->void{}}",
            "T001",
        ),
        (
            "struct R{n:i64}\nimpl Drop for R{fn drop(self:mut R)->void{let moved=move deref self}}",
            "B001",
        ),
        (
            "struct R{b:Bytes}\nimpl Drop for R{fn drop(self:mut R)->void{let moved=move self.b}}",
            "B001",
        ),
        (
            "enum R{A(Bytes),B}\nimpl Drop for R{fn drop(self:mut R)->void{}}\nfn consume(r:R)->i64{match r{R.A(n)=>{i64.from(n.len())},R.B=>{0}}}",
            "B001",
        ),
        (
            "struct R[origin a]{n:i64}\nimpl Drop for R[origin static]{fn drop(self:mut R[origin static])->void{}}",
            "T001",
        ),
        (
            "struct R[origin a,origin b]{n:i64}\nimpl[origin a,origin b] Drop for R[origin a,origin a]{fn drop(self:mut R[origin a,origin a])->void{}}",
            "T001",
        ),
        (
            "struct R[origin a]{n:i64}\nimpl[origin a] Drop for R[origin a] where origin a:static {fn drop(self:mut R[origin a])->void{}}",
            "T001",
        ),
    ] {
        let error = vero::check_source(&format!("{declarations}\nfn main()->i64{{0}}"))
            .err()
            .unwrap_or_else(|| panic!("accepted {declarations}"));
        assert_eq!(error.code, code, "{declarations}: {}", error.message);
    }
    vero::check_source("struct R[origin a] where origin a:static {n:i64}\nimpl[origin x] Drop for R[origin x]{fn drop(self:mut R[origin x])->void{}}\nfn main()->i64{let r=R[origin static]{n:3};0}").unwrap();
    // Distinct rigid phantom origins must instantiate the Drop function's
    // permuted binder order, rather than using the nominal argument order.
    vero::check_source(
        r#"
struct R[origin a,origin b] where origin a:b {n:i64}
impl[origin x,origin y] Drop for R[origin y,origin x]{fn drop(self:mut R[origin y,origin x])->void{}}
fn check[origin a,origin b](a:ref[a] i64,b:ref[b] i64)->i64 where origin a:b {
    let r:R[origin a,origin b]=R{n:3}
    0
}
fn main()->i64{0}
"#,
    )
    .unwrap();
}

#[test]
fn drop_rejects_moved_self_and_the_wrong_target_layer() {
    for (header, code) in [
        ("move self:R", "parse"),
        ("mut self:R", "parse"),
        ("self:mut mut R", "T001"),
    ] {
        let source = format!(
            "struct R{{n:i64}}\nimpl Drop for R{{fn drop({header})->void{{}}}}\nfn main()->i64{{0}}"
        );
        let error = vero::check_source(&source)
            .err()
            .expect("invalid Drop receiver accepted");
        assert_eq!(error.code, code, "{source}: {}", error.message);
    }
}

#[test]
fn native_drop_uses_existing_regions_transfers_and_field_order() {
    let directory = Directory::new();
    let binary=directory.build(&format!(r#"{LOG}
struct Parent{{a:Log,b:Log}}
impl Drop for Parent{{fn drop(self:mut Parent)->void{{let _=print_i64(0);let old=replace(mut self.a,Log{{n:13}})}}}}
fn take(a:Log,b:Log)->void{{let local=Log{{n:3}}}}
enum Choice{{Item(Log),None}}
impl Drop for Choice{{fn drop(self:mut Choice)->void{{let _=print_i64(14)}}}}
struct Zero{{}}
impl Drop for Zero{{fn drop(self:mut Zero)->void{{let _=print_i64(16)}}}}
fn main()->i64{{
    {{let outer=Log{{n:4}};take(Log{{n:1}},{{let inner=Log{{n:5}};Log{{n:2}}}})}}
    {{let _=Log{{n:6}};var first=Log{{n:7}};var second=Log{{n:8}};second=Log{{n:9}};let old=replace(mut second,Log{{n:10}});swap(mut first,mut second)}}
    {{let parent=Parent{{b:Log{{n:12}},a:Log{{n:11}}}}}}
    {{let one=Choice.Item(Log{{n:15}});let empty=Choice.None}}
    {{var zeros:List[Zero]=List[_].new();zeros.try_push(Zero{{}}).unwrap();zeros.try_push(Zero{{}}).unwrap()}}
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
        include_str!("../fixtures/drop/replacement_destroys_initialized_caller_subtrees_without_owning_the_slot.vro"),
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
    directory.write("resource.vro",r#"import std.process

pub struct Resource{n:i64}
impl Resource{pub fn new(n:i64)->Resource{Resource{n:n}}}
impl Drop for Resource{fn drop(self:mut Resource)->void{let _=print_i64(self.n)}}
pub struct Context{n:i64}
impl Context{pub fn new()->Context{Context{n:0}}}
impl Drop for Context{fn drop(self:mut Context)->void{match process.args().get(0){Some(b)=>{let _=print_view(b.view())},.None=>{let _=print_view(b"missing")}}}}
"#);
    let binary = directory.build(
        include_str!("../fixtures/drop/native_drop_crosses_errors_jumps_and_runtime_callbacks_with_context.vro"),
        "edges",
    );
    expect(
        &Command::new(binary).arg("X").output().unwrap(),
        0,
        b"1\n2\nE3\n4\n4\n6\n5\n7\n8\nXX",
        b"",
    );
    let foreign=directory.write("foreign.vro","import \"resource.vro\" as r\nimpl Drop for r.Resource{fn drop(self:mut r.Resource)->void{}}\nfn main()->i64{0}");
    assert!(vero::compile(&foreign).err().unwrap().contains("N003"));
    let explicit = directory.write(
        "explicit.vro",
        "import \"resource.vro\" as r\nfn main()->i64{r.Resource.new(1).drop(unknown);0}",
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
struct R{n:i64}
impl Drop for R{fn drop(self:mut R)->void{let _=print_i64(self.n);var zero=0;let _=1/zero}}
fn main()->i64{let earlier=R{n:1};let later=R{n:2};0}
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
