use crate::support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

#[test]
fn selected_heads_finish_before_bodies_without_dropping_outer_or_named_owners() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/match_temporaries/selected_heads_finish_before_bodies_without_dropping_outer_or_named_owners.vro"),
        "match-head-order",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"10\n11\n24\n20\n22\n31\n30\n40\n41\n60\n63\n61\n71\n72\n1000\n70\n80\n9\n90\n91\n110\n6\n120\n10\n130\n91\n140\n141\n142\n101\n102\n",
        b"",
    );
}

#[test]
fn independent_copies_survive_head_cleanup_and_cleanup_does_not_reselect() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/match_temporaries/independent_copies_survive_head_cleanup_and_cleanup_does_not_reselect.vro"),
        "match-head-copies",
    );
    expect(&Command::new(binary).output().unwrap(), 0, b"8\n200\n", b"");
}

#[test]
fn retained_views_cannot_keep_match_head_temporaries_alive() {
    for source in [
        "struct Pair{left:I64};fn f()->I64{match (ref Pair{left:1}){Pair{left}=>{deref left}}}",
        "struct Pair{left:I64};struct Guard['a]{pair:mut[a] Pair};impl['a] Drop for Guard['a]{fn drop(self:mut Guard['a])->void{self.pair.left=2}};fn f()->I64{var pair=Pair{left:1};match (ref Guard{pair:mut pair}){Guard{pair:Pair{left}}=>{deref left}}}",
    ] {
        let error = check_source(source)
            .err()
            .expect("temporary owner survived into arm");
        assert!(matches!(error.code, "B002" | "B003"), "{error:?}");
        assert!(
            error
                .related
                .iter()
                .any(|note| note.message.contains("before the selected arm")),
            "{error:?}"
        );
    }
}
