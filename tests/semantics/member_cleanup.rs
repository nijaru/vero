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

#[test]
fn unknown_owned_payloads_with_known_exclusive_frontiers_remain_staged() {
    let directory = Directory::new();
    let file = directory.write(
        "unknown.vro",
        "struct Mixed[origin a,T]{output:mut[a] i64,item:T}\nfn consume[origin a,T](xs:List[Mixed[origin a,T]])->void{}\nfn main()->i64{0}",
    );
    let error = vero::compile(&file)
        .err()
        .expect("accepted unknown owned member");
    assert!(
        error.contains(": T010: exclusive collection member cleanup with unknown owned payloads"),
        "{error}"
    );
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
