use crate::support;

use std::{path::Path, process::Command};
use support::{Directory, expect};

fn library(directory: &Directory) {
    directory.write(
        "line.vro",
        include_str!("../../examples/resources/line.vro"),
    );
}

#[test]
fn published_batch_finishes_actual_buffers_through_concrete_helpers() {
    let directory = Directory::new();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/resources/batch.vro");
    let expected = b"A\nA\nB\nA\nC\n";
    let binary = directory.build_file(&source, "batch");
    expect(&Command::new(binary).output().unwrap(), 0, expected, b"");

    library(&directory);
    directory.write(
        "batch.vro",
        include_str!("../../examples/resources/batch.vro"),
    );
    let binary = directory.build(
        include_str!("../fixtures/member_cleanup/published_batch_finishes_actual_buffers_through_concrete_helpers.vro"),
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
        include_str!("../fixtures/member_cleanup/nested_and_variant_members_destroy_through_concrete_and_opaque_owners.vro"),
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
        include_str!("../fixtures/member_cleanup/cleanup_keeps_independent_copies_but_retires_the_destroyed_population.vro"),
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
            "fn main()->i64{var b=Bytes.new();var xs:List[line.Line]=List[_].new();xs.try_push(line.Line.new(mut b).unwrap()).unwrap();let shared=ref xs;shared[0].finish();0}",
            "B004",
        ),
        (
            "held",
            "fn consume[origin a](xs:List[line.Line[origin a]])->void{}\nfn main()->Result[i64,IoError]{var b=Bytes.new();var xs:List[line.Line]=List[_].new();xs.try_push(line.Line.new(mut b).unwrap()).unwrap();let saved=xs[0].get().view();consume(xs);print_view(saved)?;Ok(0)}",
            "B002",
        ),
        (
            "composed-held",
            "struct Outer[origin a]{writer:line.Line[origin a]}\nimpl[origin a] Drop for Outer[origin a]{fn drop(self:mut Outer[origin a])->void{self.writer.finish()}}\nfn consume[origin a](xs:List[Outer[origin a]])->void{}\nfn main()->Result[i64,IoError]{var b=Bytes.new();var xs:List[Outer]=List[_].new();xs.try_push(Outer{writer:line.Line.new(mut b).unwrap()}).unwrap();let saved=xs[0].writer.get().view();consume(xs);print_view(saved)?;Ok(0)}",
            "B002",
        ),
        (
            "composed-backing",
            "struct Child[origin a]{n:mut[a] i64}\nimpl[origin a] Drop for Child[origin a]{fn drop(self:mut Child[origin a])->void{deref self.n=deref self.n+1}}\nstruct Outer[origin a]{child:Child[origin a]}\nimpl[origin a] Drop for Outer[origin a]{fn drop(self:mut Outer[origin a])->void{}}\nfn main()->i64{var n=0;var xs:List[Outer]=List[_].new();xs.try_push(Outer{child:Child{n:mut n}}).unwrap();n=9;0}",
            "B002",
        ),
        (
            "retained",
            "struct Item[origin a,origin b]{writer:line.Line[origin a],view:ByteView[origin b]}\nfn identity[T](x:T)->T{x}\nfn main()->Result[i64,IoError]{var a=Bytes.new();var b=Bytes.new();let saved={var xs:List[Item]=List[_].new();xs.try_push(Item{writer:line.Line.new(mut a).unwrap(),view:b.view()}).unwrap();identity(xs[0].view)};let _=b.push(67);print_view(saved)?;Ok(0)}",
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
        include_str!("../fixtures/member_cleanup/composed_hooks_destroy_current_children_and_reuse_actual_backings.vro"),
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
        include_str!("../fixtures/member_cleanup/terminal_hooks_use_post_hook_children_and_dying_full_expression_storage.vro"),
        "terminal",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n9\n7\n2\n2\n4\n",
        b"",
    );
}

fn lease_library(directory: &Directory) {
    directory.write(
        "explicit_pool.vro",
        include_str!("../../examples/resources/explicit_pool.vro"),
    );
    directory.write(
        "drain.vro",
        include_str!("../../examples/resources/explicit_list.vro"),
    );
    directory.write(
        "early.vro",
        include_str!("../fixtures/member_cleanup/generic_lease_early_exit.vro"),
    );
}

#[test]
fn imported_generic_drain_handles_empty_full_and_early_exits() {
    let directory = Directory::new();
    lease_library(&directory);
    let binary = directory.build(
        r#"
import "drain.vro" as drain
import "early.vro" as early
import "explicit_pool.vro" as loans

struct Stamp { id: int }
impl Drop for Stamp {
    fn drop(self: mut Self) { print_i64(i64.from(self.id)).unwrap() }
}

fn main() {
    drain.release_all(List[loans.Lease[origin static, int]].new())

    var p = loans.Pool.new(7)
    var q = loans.Pool.new(9)
    var queue = List[_].new()
    queue.push(p.checkout().unwrap())
    queue.push(q.checkout().unwrap())
    drain.release_all(queue)
    let p = p.checkout().unwrap()
    let q = q.checkout().unwrap()
    assert(deref p.get() == 7 and deref q.get() == 9)
    p.release()
    q.release()

    var first = loans.Pool.new(Stamp {id: 1})
    var second = loans.Pool.new(Stamp {id: 2})
    var queue = List[_].new()
    queue.push(first.checkout().unwrap())
    queue.push(second.checkout().unwrap())
    early.release_first(queue)
    print_i64(10).unwrap()
    assert(match first.checkout() {
        Err(_) => true,
        Ok(_) => false,
    })
    let item = second.checkout().unwrap().detach()
    assert(item.id == 2)
    drop(item)
    print_i64(20).unwrap()
}
"#,
        "generic-drain",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n10\n2\n20\n",
        b"",
    );
}

#[test]
fn a_generic_drain_retains_backing_loans_published_in_the_pool() {
    let directory = Directory::new();
    lease_library(&directory);
    let source = r#"
import "drain.vro" as drain
import "explicit_pool.vro" as loans

fn main() {
    var backing: int = 7
    var pool = loans.Pool.new(mut backing)
    var queue = List[_].new()
    queue.push(pool.checkout().unwrap())
    drain.release_all(queue)
    let held = pool.checkout().unwrap().detach()
    assert(deref held == 7)
    deref held = 8
    assert(backing == 8)
}
"#;
    let binary = directory.build(source, "drain-backing");
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");

    let invalid = source.replace("    let held", "    backing = 0\n    let held");
    let file = directory.write("backing-conflict.vro", invalid);
    let error = vero::compile(&file)
        .err()
        .expect("lost published backing loan");
    assert!(
        error.contains(": B002: live loan") && error.contains("backing = 0"),
        "{error}"
    );
}

#[test]
fn two_exact_pools_can_recheckout_disjoint_payloads_after_a_generic_call() {
    let directory = Directory::new();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/resources/explicit_list.vro");
    let binary = directory.build_file(&source, "coupled-drain");
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");

    lease_library(&directory);
    let binary = directory.build(
        include_str!("../fixtures/member_cleanup/reassigned_lease_slots.vro"),
        "reassigned",
    );
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");
}

#[test]
fn an_affine_slot_image_does_not_preserve_the_original_backing_mapping() {
    let directory = Directory::new();
    lease_library(&directory);
    let file = directory.write(
        "mapping.vro",
        r#"
import "drain.vro" as drain
import "explicit_pool.vro" as loans

fn main() {
    var a: int = 7
    var b: int = 9
    var p = loans.Pool.new(mut a)
    var q = loans.Pool.new(mut b)
    var work = List[_].new()
    work.push(p.checkout().unwrap())
    work.push(q.checkout().unwrap())
    drain.release_all(work)
    drop(p.checkout().unwrap().detach())
    # The interface doesn't promise which backing the other slot retains.
    a = 0
    let saved = q.checkout().unwrap().detach()
    assert(deref saved == 9)
}
"#,
    );
    let error = vero::compile(&file)
        .err()
        .expect("assumed the original payload mapping");
    assert!(
        error.contains(": B002: live loan") && error.contains("a = 0"),
        "{error}"
    );
}

#[test]
fn coupled_publication_keeps_old_payloads_in_the_caller_inventory() {
    let directory = Directory::new();
    let source = include_str!("../fixtures/member_cleanup/occupied_lease_slots.vro");
    let binary = directory.build(source, "occupied");
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");

    let invalid = source.replace("    let x = take", "    old_first = 0\n    let x = take");
    let file = directory.write("occupied-conflict.vro", invalid);
    let error = vero::compile(&file)
        .err()
        .expect("lost possible original slot contents");
    assert!(
        error.contains(": B002: live loan") && error.contains("old_first = 0"),
        "{error}"
    );
}

#[test]
fn an_opaque_getter_still_prevents_releasing_the_extracted_lease() {
    let directory = Directory::new();
    lease_library(&directory);
    let file = directory.write(
        "held-getter.vro",
        r#"
import "explicit_pool.vro" as loans
fn read[T](value: ref T) {}
fn invalid[origin a, T](items: List[loans.Lease[origin a, T]]) {
    var queue = items
    let Some(lease) = queue.pop() else { return }
    let held = lease.get()
    lease.release()
    read(held)
}
"#,
    );
    let error = vero::compile(&file)
        .err()
        .expect("released a leased payload");
    assert!(
        error.contains(": B002: live loan") && error.contains("lease.release()"),
        "{error}"
    );
}

#[test]
fn mixed_member_cleanup_checks_known_hooks_and_destroys_the_actual_opaque_fields() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
struct Mixed[origin a, T] { output: mut[a] int, item: T }
impl [origin a, T] Drop for Mixed[origin a, T] {
    fn drop(self: mut Self) {
        deref self.output = deref self.output + 1
    }
}

struct Stamp[origin a] { count: mut[a] int }
impl [origin a] Drop for Stamp[origin a] {
    fn drop(self: mut Self) { deref self.count = deref self.count + 10 }
}

fn consume[origin a, T](xs: List[Mixed[origin a, T]]) { drop(xs) }

fn main() {
    var x: int = 0
    var y: int = 1
    var c: int = 2
    var d: int = 3
    var xs = List[_].new()
    xs.push(Mixed {output: mut x, item: Stamp {count: mut c}})
    xs.push(Mixed {output: mut y, item: Stamp {count: mut d}})
    consume(xs)
    assert(x == 1 and y == 2 and c == 12 and d == 13)
}
"#,
        "mixed-member",
    );
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");
}

#[test]
fn line_constructor_refusal_keeps_the_borrowed_buffer_reusable_for_retry() {
    let directory = Directory::new();
    library(&directory);
    let source = r#"
import "line.vro"
import std.alloc.AllocationError

fn open_line[origin data](output: mut[data] Bytes) -> Result[line.Line[origin data], AllocationError] {
    line.Line.new(output)
}

fn finish_with_retry(output: mut Bytes) -> Result[void, AllocationError] {
    var writer = line.Line.new(mut deref output) catch _ => {
        assert(output.len() == 1 and output.at(0) == 65)
        let retry = line.Line.new(mut deref output)?
        let _ = retry
        return Ok(())
    }
    writer.finish()
    Ok(())
}

fn main() -> Result[i64, IoError] {
    var first = Bytes.new()
    first.push(65) catch _ => { return Ok(1) }
    finish_with_retry(mut first) catch _ => { return Ok(2) }
    assert(first.len() == 2 and first.at(0) == 65 and first.at(1) == 10)
    var second = Bytes.new()
    second.push(66) catch _ => { return Ok(1) }
    {
        let writer = open_line(mut second) catch _ => {
            assert(second.len() == 1 and second.at(0) == 66)
            return Ok(3)
        }
        let _ = writer
    }
    assert(second.len() == 2 and second.at(0) == 66 and second.at(1) == 10)
    print_view(first.view())?
    print_view(second.view())?
    Ok(0)
}
"#;
    let binary = directory.build(source, "line-retry");
    expect(&Command::new(binary).output().unwrap(), 0, b"A\nB\n", b"");
}
