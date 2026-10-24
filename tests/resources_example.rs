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
fn public_resource_api_retains_affinity_readonly_access_and_refusal_loans() {
    let directory = Directory::new();
    libraries(&directory);
    for (name, body, code) in [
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
