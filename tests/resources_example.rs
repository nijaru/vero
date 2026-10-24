mod support;

use std::{path::Path, process::Command};
use support::{Directory, expect};

const OUTPUT: &[u8] = b"refused\nAB\nABC\nABCD\nABCD\n";

fn libraries(directory: &Directory) {
    directory.write("pool.vro", include_str!("../examples/resources/pool.vro"));
    directory.write(
        "buffer.vro",
        include_str!("../examples/resources/buffer.vro"),
    );
}

#[test]
fn published_resource_program_and_modular_forwarding_preserve_actual_owners() {
    for (file, source, output) in [
        (
            "main.vro",
            include_str!("../examples/resources/main.vro"),
            OUTPUT,
        ),
        (
            "leases.vro",
            include_str!("../examples/resources/leases.vro"),
            &b"A\nA\nB\n"[..],
        ),
        (
            "views.vro",
            include_str!("../examples/resources/views.vro"),
            &b"A\nA\nB\nA\nAC\nBD\n"[..],
        ),
    ] {
        let directory = Directory::new();
        let published = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("examples/resources")
            .join(file);
        let binary = directory.build_file(&published, "resources");
        expect(&Command::new(binary).output().unwrap(), 0, output, b"");

        // Exercise the same public source through an imported helper twice.
        libraries(&directory);
        directory.write("workload.vro", source);
        let binary = directory.build(
            r#"
import "workload.vro"
fn relay()->Result[I64,IoError]{workload.run()}
fn main()->Result[I64,IoError]{
    let first=relay()?
    if first!=0{return Ok(first)}
    relay()
}
"#,
            "forwarded",
        );
        let expected = output.repeat(2);
        expect(&Command::new(binary).output().unwrap(), 0, &expected, b"");
    }
}

#[test]
fn returned_borrow_free_payloads_keep_their_own_drop_hooks() {
    let directory = Directory::new();
    libraries(&directory);
    let binary = directory.build(
        r#"
import "pool.vro"
struct Token{id:I64}
impl Drop for Token{fn drop(self:&mut Token)->Unit{let _=print_i64(self.id)}}
fn relay[T](items:List[T])->List[T]{items}
fn main()->Result[I64,IoError]{
    {
        var first=pool.Pool.new(Token{id:1})
        var second=pool.Pool.new(Token{id:2})
        {
            var leases:List[pool.Lease[Token]]=list()
            let a=match first.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(1)}}
            let b=match second.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(2)}}
            leases.push(a);leases.push(b)
            let forwarded=relay(leases)
        }
        print_i64(3)?
    }
    print_i64(4)?;Ok(0)
}
"#,
        "payload-hooks",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"3\n2\n1\n4\n",
        b"",
    );
}

#[test]
fn returned_shared_borrowing_payloads_keep_their_observing_drop_hooks() {
    let directory = Directory::new();
    libraries(&directory);
    let binary = directory.build(
        r#"
import "pool.vro"
struct Watch['a]{view:ByteView['a]}
impl['a] Drop for Watch['a]{
    fn drop(self:&mut Watch['a])->Unit{
        let _=print_view(self.view);let _=print_view(b"\n")
    }
}
fn relay[T](items:List[T])->List[T]{items}
fn main()->Result[I64,IoError]{
    var a=bytes();a.push(65)
    var b=bytes();b.push(66)
    {
        var first=pool.Pool.new(Watch{view:a.view()})
        var second=pool.Pool.new(Watch{view:b.view()})
        {
            var leases:List[pool.Lease[Watch]]=list()
            let left=match first.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(1)}}
            let right=match second.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(2)}}
            leases.push(left);leases.push(right)
            let forwarded=relay(leases)
        }
        print_i64(3)?
    }
    print_i64(4)?;Ok(0)
}
"#,
        "shared-payload-hooks",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"3\nB\nA\n4\n",
        b"",
    );
}

#[test]
fn shared_member_referents_preserve_cleanup_and_transitive_loans() {
    let directory = Directory::new();
    libraries(&directory);
    for (name, source, conflicting_use) in [
        (
            "cleanup-retention",
            r#"
import "pool.vro"
struct Watch['a]{view:ByteView['a]}
impl['a] Drop for Watch['a]{
 fn drop(self:&mut Watch['a])->Unit{let _=print_view(self.view)}
}
fn relay[T](items:List[T])->List[T]{items}
fn main()->I64{
 var backing=bytes()
 var available=pool.Pool.new(Watch{view:backing.view()})
 {
  var leases:List[pool.Lease[Watch]]=list()
  let lease=match available.checkout(){Ok(lease)=>{lease},Err(_)=>{return 1}}
  leases.push(lease)
  let forwarded=relay(leases)
 }
 backing.push(65)
 0
}
"#,
            "backing.push(65)",
        ),
        (
            "metadata-alias",
            r#"
struct Cell['a]{value:I64,link:&'a I64}
struct Touch['slot,'data]{cell:&'slot mut Cell['data]}
impl['slot,'data] Drop for Touch['slot,'data]{
 fn drop(self:&mut Touch['slot,'data])->Unit{
  self.cell.value=self.cell.value+1
  let _=print_i64(*self.cell.link)
 }
}
fn main()->I64{
 let outside=0
 var first=Cell{value:1,link:&outside}
 var second=Cell{value:2,link:&first.value}
 var items:List[Touch]=list()
 items.push(Touch{cell:&mut second})
 items.push(Touch{cell:&mut first})
 0
}
"#,
            "&mut first",
        ),
        (
            "publication-retention",
            r#"
struct Publish['slot,'data]{source:Result[&'data mut I64,Unit],destination:&'slot mut &'data I64}
impl['slot,'data] Drop for Publish['slot,'data]{
 fn drop(self:&mut Publish['slot,'data])->Unit{
  let source=replace(&mut self.source,Err(()))
  match source{
   Ok(source)=>{*self.destination=&*source},
   Err(_)=>{}
  }
 }
}
fn relay[T](items:List[T])->List[T]{items}
fn main()->I64{
 var a=1
 let b=2
 var output=&b
 {
  var items:List[Publish]=list()
  items.push(Publish{source:Ok(&mut a),destination:&mut output})
  let forwarded=relay(items)
 }
 a=9
 *output
}
"#,
            "a=9",
        ),
    ] {
        let file = directory.write(&format!("{name}.vro"), source);
        let error = vero::compile(&file).err().expect("retained shared loan");
        assert!(error.contains(": B002:"), "{name}: {error}");
        assert!(error.contains(conflicting_use), "{name}: {error}");
    }
}

#[test]
fn public_resource_api_retains_affinity_readonly_access_and_refusal_loans() {
    let directory = Directory::new();
    libraries(&directory);
    for (name, body, code) in [
        (
            "shared-pool-retention",
            "var backing=bytes();var available=pool.Pool.new(backing.view());{var leases:List[pool.Lease[ByteView]]=list();let lease=match available.checkout(){Ok(lease)=>{lease},Err(_)=>{return 1}};leases.push(lease);let forwarded=relay(leases)};backing.push(65);let again=available.checkout();0",
            "B002",
        ),
        (
            "shared-copy-retention",
            "var backing=bytes();let saved={var available=pool.Pool.new(backing.view());var leases:List[pool.Lease[ByteView]]=list();let lease=match available.checkout(){Ok(lease)=>{lease},Err(_)=>{return 1}};leases.push(lease);let forwarded=relay(leases);*forwarded.at(0).get()};backing.push(65);I64.from(saved.len())",
            "B002",
        ),
        (
            "shared-readonly",
            "var backing=bytes();var available=pool.Pool.new(backing.view());var leases:List[pool.Lease[ByteView]]=list();let lease=match available.checkout(){Ok(lease)=>{lease},Err(_)=>{return 1}};leases.push(lease);let forwarded=relay(leases);*forwarded.at(0).get()=b\"x\";0",
            "B004",
        ),
        (
            "collection-held",
            "var bytes=bytes();bytes.push(65);var available=pool.Pool.new(bytes);var leases:List[pool.Lease[Bytes]]=list();let lease=match available.checkout(){Ok(lease)=>{lease},Err(_)=>{return 1}};leases.push(lease);let forwarded=relay(leases);let held=forwarded.at(0).get().view();let moved=forwarded;I64.from(held.len())",
            "B002",
        ),
        (
            "collection-pool",
            "var available=pool.Pool.new(bytes());var leases:List[pool.Lease[Bytes]]=list();let lease=match available.checkout(){Ok(lease)=>{lease},Err(_)=>{return 1}};leases.push(lease);let forwarded=relay(leases);let again=available.checkout();let _=forwarded;0",
            "B002",
        ),
        (
            "moved",
            "var available=pool.Pool.new(1);let lease=match available.checkout(){Ok(lease)=>{lease},Err(_)=>{return 1}};let moved=lease;*lease.get()",
            "B001",
        ),
        (
            "shared",
            "var available=pool.Pool.new(1);let lease=match available.checkout(){Ok(lease)=>{lease},Err(_)=>{return 1}};*lease.get()=9;0",
            "B004",
        ),
        (
            "held",
            "var available=pool.Pool.new(1);let lease=match available.checkout(){Ok(lease)=>{lease},Err(_)=>{return 1}};let held=lease.get();let detached=lease.detach();*held",
            "B002",
        ),
        (
            "refused",
            "var backing=bytes();var available=pool.Pool.new(&mut backing);let lease=match available.checkout(){Ok(lease)=>{lease},Err(_)=>{return 1}};let refused=match buffer.try_append(lease,b\"AB\",0){Ok(_)=>{return 2},Err(refused)=>{refused}};let again=available.checkout();I64.from(refused.item.get().len())",
            "B002",
        ),
        (
            "backing",
            "var backing=bytes();var available=pool.Pool.new(&mut backing);{let lease=match available.checkout(){Ok(lease)=>{lease},Err(_)=>{return 1}}};backing.push(65);match available.checkout(){Ok(lease)=>{I64.from(lease.get().len())},Err(_)=>{1}}",
            "B002",
        ),
    ] {
        let file = directory.write(
            &format!("{name}.vro"),
            format!("import \"pool.vro\"\nimport \"buffer.vro\"\nfn relay[T](items:List[T])->List[T]{{items}}\nfn main()->I64{{{body}}}"),
        );
        let error = vero::compile(&file)
            .err()
            .unwrap_or_else(|| panic!("accepted {name}"));
        assert!(error.contains(&format!(": {code}:")), "{name}: {error}");
    }
}
