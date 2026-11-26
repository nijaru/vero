use crate::support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

const TYPES: &str = r#"
struct Pair{left:i64,right:i64}
struct Holder[origin a]{pair:mut[a] Pair}
struct Layer[origin s,origin d]{value:ref[s] Holder[origin d]}
fn deep[origin s,origin d](layer:ref Layer[origin s,origin d])->i64{let Layer{value:Holder{pair:Pair{left,..}}}=layer;deref left}
struct Box[T]{item:T}
type Boxed=Box[i64]
type BorrowBox[origin a]=Box[ref[a] i64]
fn empty[T]()->Box[List[T]]{Box{item:List[_].new()}}
fn identity[T](value:T)->T{value}
struct Cell[origin a]{value:mut[a] i64}
fn identity_record()->i64{
    var n=1
    let Cell{value}=identity(Cell{value:mut n})
    deref value=71
    n
}
fn factory_wrappers()->i64{
    let Box[List[i64]]{item:a}=loop{break empty()}
    let Box[List[i64]]{item:b}=if true{empty()}else{empty()}
    let Box[List[i64]]{item:c}=match true{true=>{empty()},false=>{empty()}}
    i64.from(a.len()+b.len()+c.len())
}
fn reference_wrappers()->i64{
    let value=Box{item:7}
    let Box{item:a}=identity(loop{break ref value})
    let Box{item:b}=identity(if true{ref value}else{ref value})
    let Box{item:c}=identity(match true{true=>{ref value},false=>{ref value}})
    deref a+deref b+deref c
}
fn from_pending()->i64{
    let a=300
    let value=Box{item:7}
    let Box{item}=loop{match a{0..=255=>{()},_=>{break ref value}}}
    deref item
}
fn alias[origin a](value:ref BorrowBox[origin a])->i64{let BorrowBox[origin a]{item}=value;deref deref item}
struct Trace{n:i64}
impl Drop for Trace{fn drop(self:mut Trace)->void{let _=print_i64(self.n)}}
struct Resources[origin a]{pair:mut[a] Pair,first:Trace,last:Trace}
struct Watched{left:i64,right:i64}
impl Drop for Watched{fn drop(self:mut Watched)->void{let _=print_i64(self.left)}}
struct WatchHolder[origin a]{value:mut[a] Watched}
struct Empty{}
struct EmptyHolder[origin a]{value:mut[a] Empty}
struct EmptyDrop{}
impl Drop for EmptyDrop{fn drop(self:mut EmptyDrop)->void{let _=print_i64(79)}}
struct EmptyDropHolder[origin a]{value:mut[a] EmptyDrop}
fn shared(value:ref Pair)->ref i64{let Pair{left,..}=value;left}
fn project[origin a,T](value:ref[a] Box[T])->ref[a] T{let Box{item}=value;item}
fn owned[origin a](value:Holder[origin a])->mut[a] i64{let Holder{pair:Pair{left,..}}=value;left}
fn borrowed[origin h,origin d](value:mut[h] Holder[origin d])->mut[h] i64{
    let Holder{pair:Pair{left,..}}=value
    left
}
fn inspect[origin a](value:ref Holder[origin a])->i64{
    let Holder{pair:Pair{left,right}}=value
    deref left+deref right
}
fn observe[origin a](value:mut[a] Pair,count:mut i64)->mut[a] Pair{deref count=deref count+1;value}
enum Packet[origin a]{Full(mut[a] Pair),Empty}
fn packet[origin a](value:Packet[origin a])->mut[a] i64{
    match value{Packet.Full(Pair{right,..})=>{right},Packet.Empty=>{loop{}}}
}
fn read(value:ref i64)->i64{deref value}
fn shared_packet[origin a](value:ref Packet[origin a])->i64{
    match identity(value){Packet.Full(Pair{left,right})=>{read(left)+read(right)},Packet.Empty=>{0}}
}
enum Number{Full(i64)}
fn scalar_identity()->i64{let e=Number.Full(73);match identity(ref e){Number.Full(n)=>{read(n)}}}
"#;

#[test]
fn native_reference_record_patterns_project_real_storage_and_keep_cleanup_order() {
    let directory = Directory::new();
    let binary = directory.build(
        &format!(
            r#"
{TYPES}
fn main()->Result[i64,IoError]{{
    var pair=Pair{{left:3,right:5}}
    print_i64(deref shared(ref pair))?
    {{let left=owned(Holder{{pair:mut pair}});deref left=7}}
    print_i64(pair.left)?
    {{
        var holder=Holder{{pair:mut pair}}
        print_i64(inspect(ref holder))?
        print_i64(deep(ref Layer{{value:ref holder}}))?
        {{let left=borrowed(mut holder);deref left=11}}
        holder.pair.right=13
    }}
    print_i64(pair.left+pair.right)?
    let boxed=Box{{item:17}}
    print_i64(deref project(ref boxed))?
    let Box[i64]{{item}}=ref boxed
    print_i64(deref item)?
    let Boxed{{item}}=ref boxed
    print_i64(deref item)?
    print_i64(alias(ref Box{{item:ref boxed.item}}))?
    let Box[List[i64]]{{item}}=empty()
    print_i64(i64.from(item.len()))?
    print_i64(from_pending())?
    print_i64(identity_record())?
    print_i64(factory_wrappers())?
    print_i64(scalar_identity())?
    print_i64(reference_wrappers())?
    var count=0
    {{let Pair{{left,..}}=observe(mut pair,mut count);deref left=19}}
    {{let Pair{{left,right}}=mut pair;deref left=19;deref right=23}}
    print_i64(count)?
    print_i64(pair.left+pair.right)?
    {{
        var descriptor=mut pair
        {{let Pair{{left,..}}=mut deref descriptor;deref left=29}}
        descriptor.right=31
    }}
    print_i64(pair.left+pair.right)?
    {{let value=Packet.Full(mut pair);print_i64(shared_packet(ref value))?;deref packet(value)=37}}
    print_i64(pair.right)?
    {{
        let resources=Resources{{pair:mut pair,first:Trace{{n:41}},last:Trace{{n:43}}}}
        let Resources{{last:kept,pair:Pair{{left,..}},..}}=resources
        print_i64(kept.n)?
        deref left=47
    }}
    print_i64(pair.left)?
    {{
        var watched=Watched{{left:53,right:59}}
        let WatchHolder{{value:Watched{{left,right}}}}=WatchHolder{{value:mut watched}}
        deref left=61
        print_i64(deref right)?
    }}
    {{var empty=Empty{{}};let EmptyHolder{{value:Empty{{}}}}=EmptyHolder{{value:mut empty}};let _=empty}}
    {{var empty=EmptyDrop{{}};let EmptyDropHolder{{value:EmptyDrop{{}}}}=EmptyDropHolder{{value:mut empty}};print_i64(83)?}}
    Ok(0)
}}
"#
        ),
        "reference-patterns",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"3\n7\n12\n7\n24\n17\n17\n17\n17\n0\n7\n71\n0\n73\n21\n1\n42\n60\n60\n37\n41\n43\n43\n47\n59\n61\n83\n79\n",
        b"",
    );
}

#[test]
fn reference_patterns_preserve_descriptor_layers_and_real_slot_leases() {
    check_source(
        r#"
struct Box[T]{item:T}
fn make[T]()->ref[static] Box[T] where T:origin static{loop{}}
fn direct()->i64{let Box[i64]{item}=loop{break make()};deref item}
fn branches()->i64{let Box[i64]{item}=if true{make()}else{make()};deref item}
fn selected()->i64{let Box[i64]{item}=match true{true=>{make()},false=>{make()}};deref item}
fn peer_context()->i64{
    let Box[i64]{item}=match true{
        true=>{loop{break loop{break make()}}},
        false=>{make[i64]()}
    }
    deref item
}
fn main()->i64{0}
"#,
    )
    .unwrap();
    check_source("struct Dead[T]{dead:never,item:T}\nfn dead[T]()->Dead[T]{loop{}}\nfn f()->Dead[i64]{dead()}\nfn main()->i64{0}").unwrap();
    check_source(
        r#"
struct Box[T]{item:T}
struct Dead[T]{dead:never,item:T}
fn dead[T](value:T)->Dead[T]{loop{}}
fn identity[T](value:T)->T{value}
fn f()->Dead[Box[i64]]{
    let value=Box{item:7}
    dead(identity(loop{break ref value}))
}
fn main()->i64{0}
"#,
    )
    .unwrap();
    for (body, code) in [
        (
            "fn invalid[origin h,origin d](value:mut[h] Holder[origin d])->mut[d] i64{let Holder{pair:Pair{left,..}}=value;left}\nfn main()->i64{0}",
            "B003",
        ),
        (
            "fn invalid[origin a](value:ref Holder[origin a])->void{let Holder{pair:Pair{left,..}}=value;deref left=9}\nfn main()->i64{0}",
            "B004",
        ),
        (
            "fn main()->i64{var pair=Pair{left:1,right:2};var descriptor=mut pair;let Pair{left,..}=descriptor;let _=descriptor;deref left}",
            "B001",
        ),
        (
            "fn main()->i64{var value=Watched{left:1,right:2};let Watched{left,..}=value;let _=value;left}",
            "B001",
        ),
        (
            "fn main()->i64{var pair=Pair{left:1,right:2};let Holder{pair}= ref Holder{pair:mut pair};pair.left}",
            "B003",
        ),
        (
            "fn main()->i64{var pair=Pair{left:1,right:2};var holder=Holder{pair:mut pair};let Holder{pair}= ref holder;pair.left=7;0}",
            "B004",
        ),
        (
            "struct Guard[origin a]{pair:mut[a] Pair}\nimpl[origin a] Drop for Guard[origin a]{fn drop(self:mut Guard[origin a])->void{}}\nfn main()->i64{var pair=Pair{left:1,right:2};let Guard{pair:Pair{left,..}}=Guard{pair:mut pair};deref left}",
            "B002",
        ),
        (
            "struct Outer{inner:EmptyDrop}\nfn main()->i64{let source=Outer{inner:EmptyDrop{}};let Outer{inner:EmptyDrop{}}=source;let _=source;0}",
            "B001",
        ),
        (
            "fn main()->i64{var empty=Empty{};let holder=EmptyHolder{value:mut empty};let child=mut deref holder.value;let EmptyHolder{value:Empty{}}=holder;let _=child;0}",
            "B002",
        ),
        (
            "fn main()->i64{let boxed:Box[i64]=Box{item:1};let Box[u8]{item}=ref boxed;deref item}",
            "T001",
        ),
    ] {
        let source = format!("{TYPES}\n{body}");
        let error = check_source(&source)
            .err()
            .unwrap_or_else(|| panic!("accepted {body}"));
        assert_eq!(error.code, code, "{body}\n{error:?}");
    }
}
