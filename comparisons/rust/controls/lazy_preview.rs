// rustc --edition=2024 comparisons/rust/controls/lazy_preview.rs -o /tmp/lazy-preview
#[allow(dead_code)]
#[path = "../src/records.rs"]
mod records;

use records::{Entry, Index};

fn matching_rows<'doc, 'query>(
    doc: &'doc Index,
    key: &'query [u8],
) -> impl Iterator<Item = Entry<'doc>> + use<'doc, 'query> {
    (0..doc.len())
        .map(move |row| doc.entry(row))
        .filter(move |row| row.key == key)
}

fn snapshot_matches<'doc, 'query>(
    doc: &'doc Index,
    key: &'query [u8],
) -> impl Iterator<Item = Entry<'doc>> + use<'doc> {
    let key = key.to_vec();
    (0..doc.len())
        .map(move |row| doc.entry(row))
        .filter(move |row| row.key == key)
}

fn main() {
    let doc = Index::parse(b"level=info\nmode=slow\nlevel=warn\nlevel=error\n".to_vec()).unwrap();
    let mut query = b"level".to_vec();
    let mut matches = matching_rows(&doc, &query);
    let first = matches.next().unwrap();
    let second = matches.next().unwrap();
    drop(matches);
    let mut frozen = snapshot_matches(&doc, &query);
    query[0] = b'L';
    assert_eq!(frozen.next().unwrap().value, b"info");
    drop(frozen);
    assert_eq!(query, b"Level");
    assert_eq!(first.value, b"info");
    assert_eq!(second.value, b"warn");

    let saved = first.value.to_vec();
    let mut old = doc.into_bytes();
    old[6] = b'I';
    assert_eq!(saved, b"info");
    println!("reused the query with two rows live; the copied row survived input recovery");
}
