use crate::support;

use std::{path::Path, process::Command};
use support::{Directory, expect};

const OUTPUT: &[u8] = b"refused\nAB\nABC\nABCD\nABCD\n";
const APPEND_CALLER: &str = include_str!("../../examples/resources/main.vro");
const OWNED_COLLECTION: &str = include_str!("../../examples/resources/leases.vro");
const EXCLUSIVE_COLLECTION: &str = include_str!("../../examples/resources/borrowed_leases.vro");
const EXCLUSIVE_OUTPUT: &[u8] = b"A\nA\nB\nAC\nBD\n";
const SHARED_COLLECTION: &str = include_str!("../../examples/resources/views.vro");

fn explicit_pool(directory: &Directory) {
    directory.write(
        "explicit_pool.vro",
        include_str!("../../examples/resources/explicit_pool.vro"),
    );
}

#[test]
fn explicit_release_ends_the_pool_loan_but_retains_the_backing() {
    let directory = Directory::new();
    explicit_pool(&directory);
    let source = include_str!("../../examples/resources/release.vro");
    let binary = directory.build(source, "explicit-release");
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");

    let release = "    lease.release()";
    for (name, source, code, operation) in [
        (
            "backing-live",
            source.replacen(release, "    lease.release()\n    data = 0", 1),
            "B002",
            "data = 0",
        ),
        (
            "lease-moved",
            source.replacen(release, "    lease.release()\n    lease.release()", 1),
            "B001",
            "lease.release()",
        ),
        (
            "implicit-discard",
            source.replace(release, "    lease;"),
            "T003",
            "must-use",
        ),
    ] {
        let error = vero::compile(&directory.write(&format!("{name}.vro"), source))
            .err()
            .expect("the invalid release variant must be rejected");
        assert!(error.contains(&format!(": {code}:")), "{name}: {error}");
        assert!(error.contains(operation), "{name}: {error}");
    }
}

#[test]
fn generic_drop_of_a_lease_destroys_the_item_and_leaves_the_pool_empty() {
    let directory = Directory::new();
    explicit_pool(&directory);
    let source = r#"
import "explicit_pool.vro" as loans

struct Ticket[origin a] { count: mut[a] int }
impl [origin a] Drop for Ticket[origin a] {
    fn drop(self: mut Self) {
        deref self.count += 1
        let _ = print_int(deref self.count)
    }
}

fn dispose[T](value: T) { drop(value) }

fn main() -> i64 {
    var count = 0
    var pool = loans.Pool.new(Ticket {count: mut count})
    let lease = pool.checkout().unwrap()
    dispose(lease)
    match pool.checkout() {
        Err(loans.Unavailable.Empty) => { let _ = print_int(2) },
        Ok(_) => { assert(false) },
    }
    drop(pool)
    assert(count == 1)
    0
}
"#;
    let binary = directory.build(source, "generic-lease-disposal");
    expect(&Command::new(binary).output().unwrap(), 0, b"1\n2\n", b"");

    let held = source.replace(
        "    dispose(lease)",
        "    let held = lease.get()\n    dispose(lease)\n    assert(deref held.count == 0)",
    );
    let error = vero::compile(&directory.write("held-while-disposing.vro", held))
        .err()
        .expect("generic drop cannot consume an owner with a live getter");
    assert!(
        error.contains(": B002:") && error.contains("dispose(lease)"),
        "{error}"
    );
}

fn append_libraries(directory: &Directory) {
    explicit_pool(directory);
    directory.write(
        "buffer.vro",
        include_str!("../../examples/resources/buffer.vro"),
    );
}

#[test]
fn published_resource_program_and_modular_forwarding_preserve_actual_owners() {
    for (file, source, output, install) in [
        (
            "main.vro",
            APPEND_CALLER,
            OUTPUT,
            append_libraries as fn(&Directory),
        ),
        (
            "leases.vro",
            OWNED_COLLECTION,
            &b"A\nA\nB\n"[..],
            explicit_pool,
        ),
        (
            "borrowed_leases.vro",
            EXCLUSIVE_COLLECTION,
            EXCLUSIVE_OUTPUT,
            explicit_pool,
        ),
        (
            "views.vro",
            SHARED_COLLECTION,
            &b"A\nA\nB\nA\nAC\nBD\n"[..],
            explicit_pool,
        ),
    ] {
        let directory = Directory::new();
        let published = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("examples/resources")
            .join(file);
        let binary = directory.build_file(&published, "resources");
        expect(&Command::new(binary).output().unwrap(), 0, output, b"");

        // Exercise the same public source through an imported helper twice.
        install(&directory);
        directory.write("workload.vro", source);
        let binary = directory.build(
            include_str!("../fixtures/resources_example/published_resource_program_and_modular_forwarding_preserve_actual_owners.vro"),
            "forwarded",
        );
        let expected = output.repeat(2);
        expect(&Command::new(binary).output().unwrap(), 0, &expected, b"");
    }
}

#[test]
fn whole_owner_forwarding_does_not_depend_on_an_identity_body() {
    let directory = Directory::new();
    explicit_pool(&directory);
    directory.write(
        "carry.vro",
        r#"
pub fn carry[Owner](value: Owner) -> Owner {
    var slot = List[Owner].new()
    slot.push(value)
    slot.pop().unwrap()
}
"#,
    );
    let identity = "fn forward[T](value: T) -> T {\n    value\n}";
    let imported = EXCLUSIVE_COLLECTION
        .replace(identity, "import \"carry.vro\"")
        .replace("forward(leases)", "carry.carry(leases)");
    assert_ne!(imported, EXCLUSIVE_COLLECTION);
    let binary = directory.build(&imported, "opaque-forward");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        EXCLUSIVE_OUTPUT,
        b"",
    );

    for (name, source, conflict) in [
        (
            "element-only",
            EXCLUSIVE_COLLECTION.replace(
                identity,
                "fn forward[T](value: List[T]) -> List[T] { value }",
            ),
            "let left = match first.checkout()",
        ),
        (
            "held-getter",
            imported.replace(
                "            let forwarded = carry.carry(leases)",
                "            let held = leases[0].get().view()\n            let forwarded = carry.carry(leases)\n            print_view(held)?",
            ),
            "carry.carry(leases)",
        ),
        (
            "pool-retains",
            imported.replace(
                "        # The drain returns the exclusive borrows",
                "        a.push(67).unwrap()\n        # The drain returns the exclusive borrows",
            ),
            "a.push(67).unwrap()",
        ),
    ] {
        let error = vero::compile(&directory.write(&format!("{name}.vro"), source))
            .err()
            .expect("whole-owner transport does not erase a live loan");
        assert!(error.contains(": B002:") && error.contains(conflict), "{name}: {error}");
    }
}

#[test]
fn explicit_append_protocol_retains_the_actual_backing_and_lease_loans() {
    let directory = Directory::new();
    append_libraries(&directory);
    for (name, before, after, operation) in [
        (
            "released-backing",
            "                lease.release()",
            "                lease.release()\n                backing.push(70).unwrap()",
            "backing.push(70)",
        ),
        (
            "held-getter",
            "            lease.detach()",
            "            let held = lease.get()\n            let detached = lease.detach()\n            assert(held.len() == 3)\n            detached",
            "lease.detach()",
        ),
        (
            "refused-live",
            "                let buffer.Refused {item: lease, error} = refused",
            "                let again = available.checkout()\n                let buffer.Refused {item: lease, error} = refused",
            "available.checkout()",
        ),
    ] {
        let source = APPEND_CALLER.replacen(before, after, 1);
        assert_ne!(source, APPEND_CALLER);
        let error = vero::compile(&directory.write(&format!("{name}.vro"), source))
            .err()
            .unwrap_or_else(|| panic!("accepted {name}"));
        assert!(
            error.contains(": B002:") && error.contains(operation),
            "{name}: {error}"
        );
    }
}

#[test]
fn owned_buffer_refusal_follows_the_saved_outcome_and_keeps_other_loans() {
    let directory = Directory::new();
    explicit_pool(&directory);
    let moved = OWNED_COLLECTION.replace(
        "match inserted {",
        "let saved = move inserted\n        match saved {",
    );
    assert_ne!(OWNED_COLLECTION, moved);
    vero::compile(&directory.write("moved.vro", &moved)).unwrap_or_else(|error| panic!("{error}"));
    let checkout = "let Ok(again) = second.checkout()";
    for (name, invalid, conflict) in [
        (
            "prefix",
            moved.replace(checkout, "let Ok(again) = first.checkout()"),
            "let Ok(again) = first.checkout()",
        ),
        (
            "refused-still-live",
            moved
                .replace(
                    "                refusal.item.release()\n                let Ok(again)",
                    "                let Ok(again)",
                )
                .replace(
                    "                again.release()",
                    "                again.release()\n                refusal.item.release()",
                ),
            checkout,
        ),
    ] {
        assert_ne!(invalid, moved);
        let error = vero::compile(&directory.write(&format!("{name}.vro"), invalid))
            .err()
            .expect("the live loan must block checkout");
        assert!(
            error.contains(": B002:") && error.contains(conflict),
            "{error}"
        );
    }
}

#[test]
fn explicit_collection_drain_checks_getters_and_surviving_shared_copies() {
    let directory = Directory::new();
    explicit_pool(&directory);
    let drain = "pool.release_all(forwarded)";
    for (name, source, operation) in [
        (
            "held-getter",
            OWNED_COLLECTION.replace(
                drain,
                "let held = forwarded[0].get().view()\n        pool.release_all(forwarded)\n        print_view(held)?",
            ),
            drain,
        ),
        (
            "held-copy",
            SHARED_COLLECTION.replace(
                "    # This copy remains valid",
                "    a.push(67).unwrap()\n    # This copy remains valid",
            ),
            "a.push(67).unwrap()",
        ),
    ] {
        let error = vero::compile(&directory.write(&format!("{name}.vro"), source))
            .err()
            .expect("the retained loan must block the operation");
        assert!(error.contains(": B002:") && error.contains(operation), "{error}");
    }
}

#[test]
fn returned_borrow_free_payloads_keep_their_own_drop_hooks() {
    let directory = Directory::new();
    explicit_pool(&directory);
    let binary = directory.build(
        include_str!("../fixtures/resources_example/returned_borrow_free_payloads_keep_their_own_drop_hooks.vro"),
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
    explicit_pool(&directory);
    let binary = directory.build(
        include_str!("../fixtures/resources_example/returned_shared_borrowing_payloads_keep_their_observing_drop_hooks.vro"),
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
    explicit_pool(&directory);
    for (name, source, conflicting_use) in [
        (
            "cleanup-retention",
            r#"
import "explicit_pool.vro" as pool
struct Watch[origin a]{view:ByteView[origin a]}
impl[origin a] Drop for Watch[origin a]{
 fn drop(self:mut Watch[origin a])->void{let _=print_view(self.view)}
}
fn relay[T](items:List[T])->List[T]{items}
fn main()->i64{
 var backing=Bytes.new()
 var available=pool.Pool.new(Watch{view:backing.view()})
 {
  var leases:List[pool.Lease[Watch]]=List[_].new()
  let lease=match available.checkout(){Ok(lease)=>{lease},Err(_)=>{return 1}}
  leases.try_push(lease).unwrap()
  let forwarded=relay(leases)
  pool.release_all(forwarded)
 }
 backing.push(65).unwrap()
 0
}
"#,
            "backing.push(65)",
        ),
        (
            "metadata-alias",
            r#"
struct Cell[origin a]{value:i64,link:ref[a] i64}
struct Touch[origin slot,origin data]{cell:mut[slot] Cell[origin data]}
impl[origin slot,origin data] Drop for Touch[origin slot,origin data]{
 fn drop(self:mut Touch[origin slot,origin data])->void{
  self.cell.value=self.cell.value+1
  let _=print_i64(deref self.cell.link)
 }
}
fn main()->i64{
 let outside=0
 var first=Cell{value:1,link:ref outside}
 var second=Cell{value:2,link:ref first.value}
 var items:List[Touch]=List[_].new()
 items.try_push(Touch{cell:mut second}).unwrap()
 items.try_push(Touch{cell:mut first}).unwrap()
 0
}
"#,
            "mut first",
        ),
        (
            "publication-retention",
            r#"
struct Publish[origin slot,origin data]{source:Result[mut[data] i64,void],destination:mut[slot] ref[data] i64}
fn publish[origin slot,origin data](owner:Publish[origin slot,origin data]){
 let Publish{source,destination}=owner
 match source{
  Ok(source)=>{deref destination=ref deref source},
  Err(_)=>{}
 }
}
fn relay[T](items:List[T])->List[T]{items}
fn main()->i64{
 var a=1
 let b=2
 var output=ref b
 {
  var items:List[Publish]=List[_].new()
  items.try_push(Publish{source:Ok(mut a),destination:mut output}).unwrap()
  var forwarded=relay(items)
  publish(forwarded.pop().unwrap())
 }
 a=9
 deref output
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
fn explicit_resource_api_retains_affinity_and_readonly_access() {
    let directory = Directory::new();
    explicit_pool(&directory);
    for (name, body, code, conflicting_use) in [
        (
            "shared-pool-retention",
            "var backing=Bytes.new();var available=pool.Pool.new(backing.view());{var leases:List[pool.Lease[ByteView]]=List[_].new();let lease=match available.checkout(){Ok(lease)=>{lease},Err(_)=>{return 1}};leases.try_push(lease).unwrap();let forwarded=relay(leases);pool.release_all(forwarded)};backing.push(65).unwrap();let again=available.checkout();0",
            "B002",
            "backing.push",
        ),
        (
            "shared-copy-retention",
            "var backing=Bytes.new();let saved={var available=pool.Pool.new(backing.view());var leases:List[pool.Lease[ByteView]]=List[_].new();let lease=match available.checkout(){Ok(lease)=>{lease},Err(_)=>{return 1}};leases.try_push(lease).unwrap();let forwarded=relay(leases);let view=deref forwarded[0].get();pool.release_all(forwarded);view};backing.push(65).unwrap();i64.from(saved.len())",
            "B002",
            "backing.push",
        ),
        (
            "shared-readonly",
            "var backing=Bytes.new();var available=pool.Pool.new(backing.view());var leases:List[pool.Lease[ByteView]]=List[_].new();let lease=match available.checkout(){Ok(lease)=>{lease},Err(_)=>{return 1}};leases.try_push(lease).unwrap();let forwarded=relay(leases);deref forwarded[0].get()=b\"x\";0",
            "B004",
            "deref forwarded[0].get()",
        ),
        (
            "collection-held",
            "var bytes=Bytes.new();bytes.push(65).unwrap();var available=pool.Pool.new(bytes);var leases:List[pool.Lease[Bytes]]=List[_].new();let lease=match available.checkout(){Ok(lease)=>{lease},Err(_)=>{return 1}};leases.try_push(lease).unwrap();let forwarded=relay(leases);let held=forwarded[0].get().view();let moved=forwarded;i64.from(held.len())",
            "B002",
            "forwarded",
        ),
        (
            "collection-pool",
            "var available=pool.Pool.new(Bytes.new());var leases:List[pool.Lease[Bytes]]=List[_].new();let lease=match available.checkout(){Ok(lease)=>{lease},Err(_)=>{return 1}};leases.try_push(lease).unwrap();let forwarded=relay(leases);let again=available.checkout();pool.release_all(forwarded);0",
            "B002",
            "available.checkout",
        ),
        (
            "moved",
            "var available=pool.Pool.new(1);let lease=match available.checkout(){Ok(lease)=>{lease},Err(_)=>{return 1}};let moved=lease;deref lease.get()",
            "B001",
            "lease.get",
        ),
        (
            "shared",
            "var available=pool.Pool.new(1);let lease=match available.checkout(){Ok(lease)=>{lease},Err(_)=>{return 1}};deref lease.get()=9;0",
            "B004",
            "deref lease.get()",
        ),
        (
            "held",
            "var available=pool.Pool.new(1);let lease=match available.checkout(){Ok(lease)=>{lease},Err(_)=>{return 1}};let held=lease.get();let detached=lease.detach();deref held",
            "B002",
            "lease",
        ),
        (
            "backing",
            "var backing=Bytes.new();var available=pool.Pool.new(mut backing);{let lease=match available.checkout(){Ok(lease)=>{lease},Err(_)=>{return 1}};lease.release()};backing.push(65).unwrap();match available.checkout(){Ok(lease)=>{let size=i64.from(lease.get().len());lease.release();size},Err(_)=>{1}}",
            "B002",
            "backing.push",
        ),
    ] {
        let main = "fn main()->i64{";
        let file = directory
            .write(
                &format!("{name}.vro"),
                format!("import \"explicit_pool.vro\" as pool\nfn relay[T](items:List[T])->List[T]{{items}}\n{main}{body}}}"),
            )
            .canonicalize()
            .unwrap();
        let error = vero::compile(&file)
            .err()
            .unwrap_or_else(|| panic!("accepted {name}"));
        let column = main.len() + body.rfind(conflicting_use).unwrap() + 1;
        let location = format!("{}:3:{column}: {code}:", file.display());
        assert!(error.starts_with(&location), "{name}: {error}");
    }
}
