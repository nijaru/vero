use crate::{
    rejected_at,
    support::{Directory, expect},
};
use std::process::Command;

const POOL: &str = include_str!("../fixtures/option_resources/pool.vro");

#[test]
fn native_imported_option_pool_returns_ready_resources_and_detaches_once() {
    let directory = Directory::new();
    directory.write("pool.vro", POOL);
    let source = directory.write(
        "main.vro",
        include_str!("../fixtures/option_resources/use.vro"),
    );
    let binary = directory.build_file(&source, "option-resources");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"11\n0\n13\n42\n42\n42\n1042\n0\n",
        b"",
    );
}

#[test]
fn explicit_pool_release_retains_backing_after_the_lease_carrier_ends() {
    let source = format!(
        "{POOL}fn main()->i64{{var backing=7;var pool=Pool.new(mut backing);{{var lease=pool.checkout().unwrap();deref deref lease.get_mut()=8;lease.release()}};backing=9;let lease=pool.checkout().unwrap();let _=deref deref lease.get();0}}"
    );
    rejected_at(&source, "B002", "live loan", "backing=9");
}

#[test]
fn option_pool_getters_keep_their_actual_carrier_and_storage_leases() {
    let source = format!(
        "{POOL}fn main()->i64{{var pool=Pool.new(7);let lease=pool.checkout().unwrap();let held=lease.get();let detached=lease.detach();let _=deref held;0}}"
    );
    rejected_at(&source, "B002", "live", "lease.detach()");
    let source = format!(
        "{POOL}fn main()->i64{{var pool=Pool.new(7);var lease=pool.checkout().unwrap();let held=lease.get_mut();let again=pool.checkout();let _=deref held;0}}"
    );
    rejected_at(&source, "B002", "live", "let again=pool.checkout()");
    let source = format!(
        "{POOL}fn main()->i64{{var pool=Pool.new(7);let lease=pool.checkout().unwrap();deref lease.get()=9;0}}"
    );
    rejected_at(&source, "B004", "exclusive mut", "deref lease.get()=9");
    let escaping = "{var lease=pool.checkout().unwrap();mut deref deref lease.get_mut()}";
    let source = format!(
        "{POOL}fn main()->i64{{var backing=7;var pool=Pool.new(mut backing);let child={escaping};deref child=2;0}}"
    );
    rejected_at(&source, "B003", "escapes its owner scope", escaping);
}
