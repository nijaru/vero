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
    let directory = Directory::new();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/resources/main.vro");
    let binary = directory.build_file(&source, "resources");
    expect(&Command::new(binary).output().unwrap(), 0, OUTPUT, b"");

    // The same published implementation must survive an imported helper and
    // repeated invocation, not gain permission from a particular call site.
    libraries(&directory);
    directory.write(
        "workload.vro",
        include_str!("../examples/resources/main.vro"),
    );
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
    let expected = OUTPUT.repeat(2);
    expect(&Command::new(binary).output().unwrap(), 0, &expected, b"");
}

#[test]
fn public_resource_api_retains_affinity_readonly_access_and_refusal_loans() {
    let directory = Directory::new();
    libraries(&directory);
    for (name, body, code) in [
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
            format!("import \"pool.vro\"\nimport \"buffer.vro\"\nfn main()->I64{{{body}}}"),
        );
        let error = vero::compile(&file)
            .err()
            .unwrap_or_else(|| panic!("accepted {name}"));
        assert!(error.contains(&format!(": {code}:")), "{name}: {error}");
    }
}
