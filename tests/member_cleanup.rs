mod support;

use std::{path::Path, process::Command};
use support::{Directory, expect};

fn library(directory: &Directory) {
    directory.write("line.vro", include_str!("../examples/resources/line.vro"));
}

#[test]
fn published_batch_finishes_actual_buffers_through_concrete_helpers() {
    let directory = Directory::new();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/resources/batch.vro");
    let expected = b"A\nA\nB\nA\nC\n";
    let binary = directory.build_file(&source, "batch");
    expect(&Command::new(binary).output().unwrap(), 0, expected, b"");

    library(&directory);
    directory.write("batch.vro", include_str!("../examples/resources/batch.vro"));
    let binary = directory.build(
        r#"
import "batch.vro"
fn relay()->Result[I64,IoError]{batch.run()}
fn main()->Result[I64,IoError]{
    let first=relay()?
    if first!=0{return Ok(first)}
    relay()
}
"#,
        "forwarded",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        &expected.repeat(2),
        b"",
    );
}

#[test]
fn nested_and_variant_members_destroy_through_concrete_and_opaque_owners() {
    let directory = Directory::new();
    library(&directory);
    let binary = directory.build(
        r#"
import "line.vro"
enum Either['a]{A(line.Line['a]),B(line.Line['a])}
fn identity[T](x:T)->T{x}
fn forward['a](xs:List[line.Line['a]])->List[line.Line['a]]{xs}
fn nested['a](xs:List[List[line.Line['a]]])->Unit{let _=identity(xs)}
fn variants['a](xs:List[Either['a]])->Unit{let _=identity(xs)}
struct Bag['a]{nested:List[List[line.Line['a]]],variants:List[Either['a]]}
struct Wrap[T]{value:T}
fn opaque[T](x:T)->Unit{}
fn main()->Result[I64,IoError]{
    {let empty:List[line.Line['static]]=list();let _=forward(empty)}
    var a=bytes();a.push(65)
    var b=bytes();b.push(66)
    {
        var xs:List[line.Line]=list()
        xs.push(line.Line.new(&mut a));xs.push(line.Line.new(&mut b))
        var outer:List[List[line.Line]]=list();outer.push(xs)
        nested(outer)
    }
    var c=bytes();c.push(67)
    var d=bytes();d.push(68)
    {
        var xs:List[Either]=list()
        xs.push(Either.A(line.Line.new(&mut c)));xs.push(Either.B(line.Line.new(&mut d)))
        variants(xs)
    }
    var e=bytes();e.push(69)
    var f=bytes();f.push(70)
    {
        var xs:List[line.Line]=list();xs.push(line.Line.new(&mut e))
        var outer:List[List[line.Line]]=list();outer.push(xs)
        var ys:List[Either]=list();ys.push(Either.B(line.Line.new(&mut f)))
        opaque(Bag{nested:outer,variants:ys})
    }
    var g=bytes();g.push(71)
    {
        var xs:List[Wrap[Wrap[line.Line]]]=list()
        xs.push(Wrap{value:Wrap{value:line.Line.new(&mut g)}})
    }
    print_view(a.view())?;print_view(b.view())?;print_view(c.view())?
    print_view(d.view())?;print_view(e.view())?;print_view(f.view())?;print_view(g.view())?
    Ok(0)
}
"#,
        "shapes",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"A\nB\nC\nD\nE\nF\nG\n",
        b"",
    );
}

#[test]
fn cleanup_keeps_independent_copies_but_retires_the_destroyed_population() {
    let directory = Directory::new();
    library(&directory);
    let binary = directory.build(
        r#"
import "line.vro"
struct Item['a,'b]{writer:line.Line['a],view:ByteView['b]}
fn identity[T](x:T)->T{x}
fn main()->Result[I64,IoError]{
    var a=bytes();a.push(65)
    var b=bytes();b.push(66);b.push(10)
    let saved={
        var xs:List[Item]=list()
        xs.push(Item{writer:line.Line.new(&mut a),view:b.view()})
        identity(xs.at(0).view)
    }
    a.push(67);a.push(10)
    print_view(saved)?;print_view(a.view())?
    Ok(0)
}
"#,
        "copied",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"B\nA\nC\n",
        b"",
    );

    for (name, source, code) in [
        (
            "readonly",
            "fn main()->I64{var b=bytes();var xs:List[line.Line]=list();xs.push(line.Line.new(&mut b));xs.at(0).finish();0}",
            "B004",
        ),
        (
            "held",
            "fn consume['a](xs:List[line.Line['a]])->Unit{}\nfn main()->Result[I64,IoError]{var b=bytes();var xs:List[line.Line]=list();xs.push(line.Line.new(&mut b));let saved=xs.at(0).get().view();consume(xs);print_view(saved)?;Ok(0)}",
            "B002",
        ),
        (
            "composed-held",
            "struct Outer['a]{writer:line.Line['a]}\nimpl['a] Drop for Outer['a]{fn drop(self:&mut Outer['a])->Unit{self.writer.finish()}}\nfn consume['a](xs:List[Outer['a]])->Unit{}\nfn main()->Result[I64,IoError]{var b=bytes();var xs:List[Outer]=list();xs.push(Outer{writer:line.Line.new(&mut b)});let saved=xs.at(0).writer.get().view();consume(xs);print_view(saved)?;Ok(0)}",
            "B002",
        ),
        (
            "composed-backing",
            "struct Child['a]{n:&'a mut I64}\nimpl['a] Drop for Child['a]{fn drop(self:&mut Child['a])->Unit{*self.n=*self.n+1}}\nstruct Outer['a]{child:Child['a]}\nimpl['a] Drop for Outer['a]{fn drop(self:&mut Outer['a])->Unit{}}\nfn main()->I64{var n=0;var xs:List[Outer]=list();xs.push(Outer{child:Child{n:&mut n}});n=9;0}",
            "B002",
        ),
        (
            "retained",
            "struct Item['a,'b]{writer:line.Line['a],view:ByteView['b]}\nfn identity[T](x:T)->T{x}\nfn main()->Result[I64,IoError]{var a=bytes();var b=bytes();let saved={var xs:List[Item]=list();xs.push(Item{writer:line.Line.new(&mut a),view:b.view()});identity(xs.at(0).view)};b.push(67);print_view(saved)?;Ok(0)}",
            "B002",
        ),
    ] {
        let file = directory.write(
            &format!("{name}.vro"),
            format!("import \"line.vro\"\n{source}"),
        );
        let error = vero::compile(&file)
            .err()
            .unwrap_or_else(|| panic!("accepted {name}"));
        assert!(error.contains(&format!(": {code}:")), "{name}: {error}");
    }
}

#[test]
fn composed_hooks_destroy_current_children_and_reuse_actual_backings() {
    let directory = Directory::new();
    library(&directory);
    let binary = directory.build(
        r#"
import "line.vro"
struct Counted['a,'b]{writer:line.Line['a],count:&'b mut I64}
impl['a,'b] Drop for Counted['a,'b]{
    fn drop(self:&mut Counted['a,'b])->Unit{
        self.writer.finish()
        *self.count=*self.count+1
    }
}
fn forward['a,'b](xs:List[Counted['a,'b]])->List[Counted['a,'b]]{xs}
struct Child['a]{value:&'a mut I64}
impl['a] Drop for Child['a]{
    fn drop(self:&mut Child['a])->Unit{
        *self.value=*self.value+10
        let _=print_i64(*self.value)
    }
}
enum Choice['a]{First(Child['a]),Last(Child['a]),Empty}
impl['a] Drop for Choice['a]{
    fn drop(self:&mut Choice['a])->Unit{
        match self{
            Choice.First(child)=>{*child.value=*child.value+1},
            Choice.Last(child)=>{*child.value=*child.value+1},
            Choice.Empty=>{}
        }
    }
}
struct Pair['a]{first:Choice['a],second:Choice['a]}
impl['a] Drop for Pair['a]{
    fn drop(self:&mut Pair['a])->Unit{
        let first=replace(&mut self.first,Choice.Empty)
        self.first=replace(&mut self.second,Choice.Empty)
        self.second=first
    }
}
fn main()->Result[I64,IoError]{
    var a=bytes();a.push(65)
    var b=bytes();b.push(66)
    var first=0;var second=0
    {
        var xs:List[Counted]=list()
        xs.push(Counted{writer:line.Line.new(&mut a),count:&mut first})
        xs.push(Counted{writer:line.Line.new(&mut b),count:&mut second})
        let values=forward(xs)
        print_view(values.at(0).writer.get().view())?;print_view(b"\n")?
    }
    print_view(a.view())?;print_view(b.view())?
    print_i64(first)?;print_i64(second)?
    a.push(67);a.push(10);print_view(a.view())?
    var n=0;var m=2
    {
        var xs:List[Pair]=list()
        xs.push(Pair{first:Choice.First(Child{value:&mut n}),second:Choice.Last(Child{value:&mut m})})
    }
    print_i64(n)?;print_i64(m)?
    Ok(0)
}
"#,
        "composed",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"A\nA\nB\n1\n1\nA\nC\n13\n11\n11\n13\n",
        b"",
    );
}

#[test]
fn terminal_hooks_use_post_hook_children_and_dying_full_expression_storage() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
enum Child{A(I64),B(I64)}
impl Drop for Child{
    fn drop(self:&mut Child)->Unit{
        match self{
            Child.A(n)=>{let _=print_i64(*n)},
            Child.B(n)=>{let _=print_i64(*n)}
        }
    }
}
struct Parent['a]{p:&'a mut I64,child:Child}
impl['a] Drop for Parent['a]{
    fn drop(self:&mut Parent['a])->Unit{*self.p=7;self.child=Child.B(9)}
}
struct Terminal['a,'b]{p:&'a mut I64,source:&'b Bytes,view:ByteView['b]}
impl['a,'b] Drop for Terminal['a,'b]{
    fn drop(self:&mut Terminal['a,'b])->Unit{
        self.view=self.source.view()
        *self.p=*self.p+I64.from(self.view.len())
    }
}
fn one['a,'b](x:Terminal['a,'b])->List[Terminal['a,'b]]{
    var xs:List[Terminal]=list();xs.push(x);xs
}
fn source()->Bytes{var b=bytes();b.push(65);b}
struct Typed['a,T]{p:&'a mut I64,item:T}
impl['a,T] Drop for Typed['a,T]{
    fn drop(self:&mut Typed['a,T])->Unit{*self.p=*self.p+1}
}
fn main()->Result[I64,IoError]{
    var n=0
    {var xs:List[Parent]=list();xs.push(Parent{p:&mut n,child:Child.A(1)})}
    print_i64(n)?
    var total=0
    var passes=0
    while passes<2{
        let _=one(Terminal{p:&mut total,source:&source(),view:b""})
        passes=passes+1
    }
    print_i64(total)?
    var hits=0
    var spare=4
    var i=0
    while i<2{
        var xs:List[Typed[&mut I64]]=list()
        xs.push(Typed{p:&mut hits,item:&mut spare})
        i=i+1
    }
    print_i64(hits)?;print_i64(spare)?
    Ok(0)
}
"#,
        "terminal",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n9\n7\n2\n2\n4\n",
        b"",
    );
}

#[test]
fn unknown_owned_payloads_with_known_exclusive_frontiers_remain_staged() {
    let directory = Directory::new();
    let file = directory.write(
        "unknown.vro",
        "struct Mixed['a,T]{output:&'a mut I64,item:T}\nfn consume['a,T](xs:List[Mixed['a,T]])->Unit{}\nfn main()->I64{0}",
    );
    let error = vero::compile(&file)
        .err()
        .expect("accepted unknown owned member");
    assert!(
        error.contains(": T010: exclusive collection member cleanup with unknown owned payloads"),
        "{error}"
    );
}
