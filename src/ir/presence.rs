//! Finite tag possibilities in initialized value storage.
//!
//! This is shape evidence, not DATA, provenance, or authority. Collection
//! element multiplicity is not represented by one tag choice.
use super::{CheckedProgram, Ty, borrowing::Component};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Presence {
    tags: BTreeMap<Vec<Component>, BTreeSet<usize>>,
}

// Callers must establish that these paths belong to the SAME current owned
// occurrence. This contradicts guards, not physical referent addresses.
pub(crate) fn incompatible(left: &[Component], right: &[Component]) -> bool {
    for (a, b) in left.iter().zip(right) {
        if *a == Component::Element || *b == Component::Element {
            return false;
        }
        if a != b {
            return matches!((a, b), (Component::Variant(_), Component::Variant(_)));
        }
    }
    false
}

impl Presence {
    // Universal presence only, not a guard-qualified payload certificate.
    pub fn contains_always(&self, path: &[Component]) -> bool {
        for (index, part) in path.iter().enumerate() {
            match part {
                Component::Variant(tag) => {
                    if !self
                        .tags(&path[..index])
                        .is_some_and(|tags| tags.len() == 1 && tags.contains(tag))
                    {
                        return false;
                    }
                }
                Component::Element => return false,
                Component::Field(_) => {}
            }
        }
        true
    }

    // Missing shape stays unknown. Element summaries do not prove that a
    // particular element or its payload is absent; outer excluded variants do.
    pub fn may_contain(&self, path: &[Component]) -> bool {
        for (index, part) in path.iter().enumerate() {
            match part {
                Component::Variant(tag) => {
                    if self
                        .tags(&path[..index])
                        .is_some_and(|tags| !tags.contains(tag))
                    {
                        return false;
                    }
                }
                Component::Element => return true,
                Component::Field(_) => {}
            }
        }
        true
    }

    pub fn select(&mut self, path: &[Component], tag: usize) {
        self.tags.insert(path.to_vec(), BTreeSet::from([tag]));
        self.tags.retain(|nested, _| {
            !nested.starts_with(path)
                || nested.len() == path.len()
                || nested.get(path.len()) == Some(&Component::Variant(tag))
        });
    }

    pub fn tags(&self, path: &[Component]) -> Option<&BTreeSet<usize>> {
        self.tags.get(path)
    }

    // Every accessible sum node gets explicit possibilities before value flow
    // merges. Missing nested nodes then mean absent storage, not an unknown tag.
    pub fn complete(&mut self, program: &CheckedProgram, ty: &Ty) {
        let mut pending = vec![(vec![], ty.clone())];
        while let Some((path, ty)) = pending.pop() {
            // Classification is memoized across nominal DAGs. Borrow-free,
            // hook-free subgraphs have no checked cleanup/tag obligations; do
            // not unfold their potentially enormous inline field graph.
            if !program.contains_borrow(&ty) && !program.has_drop_hook(&ty) {
                continue;
            }
            let children = match &ty {
                Ty::Record(id, _) => (0..program.records[*id].fields.len())
                    .map(|field| (Component::Field(field), program.field_type(&ty, field)))
                    .collect::<Vec<_>>(),
                Ty::Enum(id, _) => {
                    let tags = self
                        .tags
                        .entry(path.clone())
                        .or_insert_with(|| (0..program.enums[*id].variants.len()).collect());
                    tags.iter()
                        .filter_map(|&tag| {
                            program
                                .variant_type(&ty, tag)
                                .map(|payload| (Component::Variant(tag), payload))
                        })
                        .collect()
                }
                Ty::Result(ok, error) => {
                    let tags = self
                        .tags
                        .entry(path.clone())
                        .or_insert_with(|| BTreeSet::from([0, 1]));
                    tags.iter()
                        .map(|&tag| {
                            (
                                Component::Variant(tag),
                                if tag == 0 {
                                    *ok.clone()
                                } else {
                                    *error.clone()
                                },
                            )
                        })
                        .collect()
                }
                // References address separate current storage. Lists may contain
                // multiple tags at once and recursive owned graphs remain finite
                // here because collection indirection is not traversed.
                _ => vec![],
            };
            for (component, child) in children {
                let mut nested = path.clone();
                nested.push(component);
                pending.push((nested, child));
            }
        }
    }

    pub fn merge(&mut self, other: &Self) {
        for (path, tags) in &other.tags {
            self.tags.entry(path.clone()).or_default().extend(tags);
        }
    }

    pub fn embed(&mut self, component: Component, other: &Self) {
        for (path, tags) in &other.tags {
            let mut nested = vec![component.clone()];
            nested.extend_from_slice(path);
            self.tags.entry(nested).or_default().extend(tags);
        }
    }

    pub fn embed_at(&mut self, prefix: &[Component], other: &Self) {
        for (path, tags) in &other.tags {
            let mut nested = prefix.to_vec();
            nested.extend_from_slice(path);
            self.tags.entry(nested).or_default().extend(tags);
        }
    }

    pub fn subtree(&self, prefix: &[Component]) -> Self {
        Self {
            tags: self
                .tags
                .iter()
                .filter(|(path, _)| path.starts_with(prefix))
                .map(|(path, tags)| (path[prefix.len()..].to_vec(), tags.clone()))
                .collect(),
        }
    }

    pub fn replace(&mut self, prefix: &[Component], value: &Self) {
        self.tags.retain(|path, _| !path.starts_with(prefix));
        for (path, tags) in &value.tags {
            let mut nested = prefix.to_vec();
            nested.extend_from_slice(path);
            self.tags.insert(nested, tags.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::{Expr, Stmt};

    const TYPES: &str = "struct Leaf{n:I64}\nimpl Drop for Leaf{fn drop(mut self:Leaf)->Unit{}}\nenum Choice{Empty,Full(Leaf)}";

    fn tags(value: &Expr) -> BTreeSet<usize> {
        value
            .borrowing
            .presence
            .tags(&[])
            .expect("sum shape")
            .clone()
    }

    #[test]
    fn absence_requires_current_owned_tags_not_missing_or_element_evidence() {
        let mut shape = Presence::default();
        assert!(shape.may_contain(&[Component::Variant(1)]));
        shape.select(&[], 0);
        assert!(!shape.may_contain(&[Component::Variant(1), Component::Element]));
        assert!(shape.may_contain(&[
            Component::Variant(0),
            Component::Element,
            Component::Variant(1)
        ]));
        assert!(shape.contains_always(&[Component::Variant(0)]));
        let mut other = Presence::default();
        other.select(&[], 1);
        shape.merge(&other);
        assert!(shape.may_contain(&[Component::Variant(0)]));
        assert!(!shape.contains_always(&[Component::Variant(0)]));
    }

    #[test]
    fn initialized_tags_survive_moves_exchange_and_opaque_mutation() {
        let program = crate::check_source(&format!(
            r#"
{TYPES}
fn mutate(mut choice:Choice)->Unit{{choice=Choice.Full(Leaf{{n:1}})}}
fn write(move target:&mut Choice)->Unit{{*target=Choice.Full(Leaf{{n:2}})}}
fn probe()->I64{{
    var choice=Choice.Empty
    let old=replace(choice,Choice.Full(Leaf{{n:0}}))
    let selected=move choice
    var changed=Choice.Empty
    mutate(changed)
    let unknown=move changed
    var referenced=Choice.Empty
    write(&mut referenced)
    let unknown_ref=move referenced
    0
}}
fn main()->I64{{0}}
"#
        ))
        .unwrap();
        let id = program
            .signatures
            .iter()
            .position(|s| s.name == "probe")
            .unwrap();
        let values = program.functions[id]
            .body
            .statements
            .iter()
            .filter_map(|stmt| {
                if let Stmt::Let { value, .. } = stmt {
                    Some(value)
                } else {
                    None
                }
            })
            .map(tags)
            .collect::<Vec<_>>();
        assert_eq!(
            values,
            vec![
                BTreeSet::from([0]),
                BTreeSet::from([0]),
                BTreeSet::from([1]),
                BTreeSet::from([0]),
                BTreeSet::from([0, 1]),
                BTreeSet::from([0]),
                BTreeSet::from([0, 1]),
            ]
        );
    }

    #[test]
    fn enclosing_retention_is_not_an_exact_subobject_shape() {
        let program=crate::check_source(r#"
struct Leaf{n:I64}
impl Drop for Leaf{fn drop(mut self:Leaf)->Unit{}}
enum Inner{Empty,Full(Leaf)}
enum Outer{A(Inner),B(Inner),C(Inner)}
fn get(value:&Outer)->&Inner{match value{Outer.A(inner)=>{inner},Outer.B(inner)=>{inner},Outer.C(inner)=>{inner}}}
fn get_mut(move value:&mut Outer)->&mut Inner{match mut *value{Outer.A(inner)=>{inner},Outer.B(inner)=>{inner},Outer.C(inner)=>{inner}}}
fn probe()->I64{
    var outer=Outer.C(Inner.Empty)
    let selected=get(&outer)
    match *selected{Inner.Empty=>{},Inner.Full(leaf)=>{}};
    *get_mut(&mut outer)=Inner.Empty
    let moved=move outer
    0
}
fn main()->I64{0}
"#).unwrap();
        let id = program
            .signatures
            .iter()
            .position(|s| s.name == "probe")
            .unwrap();
        let statements = &program.functions[id].body.statements;
        let Stmt::Expr(expr) = &statements[2] else {
            panic!("match")
        };
        let crate::ir::ExprKind::Match { value, .. } = &expr.kind else {
            panic!("match")
        };
        assert_eq!(
            tags(value),
            BTreeSet::from([0, 1]),
            "Inner must not inherit Outer's tag 2"
        );
        let Stmt::Let { value, .. } = &statements[4] else {
            panic!("move")
        };
        assert_eq!(
            tags(value),
            BTreeSet::from([0, 1, 2]),
            "unknown subobject write must invalidate Outer, not install Inner's tag"
        );
    }

    #[test]
    fn enclosing_retention_survives_derived_field_views() {
        let source = r#"
fn make()->Bytes{var b=bytes();b.push(65);b}
struct Inner{head:I64,payload:Bytes}
struct Outer{inner:Inner,padding:I64}
fn get(value:&Outer)->&Inner{&value.inner}
fn main()->I64{
    var outer=Outer{inner:Inner{head:0,payload:make()},padding:0}
    let selected=get(&outer)
    let child=selected.payload.view()
    outer.inner=Inner{head:1,payload:make()}
    I64.from(child.at(0))
}
"#;
        let error = crate::check_source(source)
            .err()
            .expect("replacement must not free the retained buffer");
        assert_eq!(error.code, "B002");
    }

    #[test]
    fn equal_recursive_types_do_not_identify_the_selected_address() {
        let program = crate::check_source(
            r#"
struct Leaf{n:I64}
impl Drop for Leaf{fn drop(mut self:Leaf)->Unit{}}
enum Node{Empty,Many(List[Node]),Full(Leaf)}
fn first(value:&Node)->&Node{
    match value{Node.Empty=>{value},Node.Many(nodes)=>{&nodes.at(0)},Node.Full(leaf)=>{value}}
}
fn probe()->I64{
    var children:List[Node]=list()
    children.push(Node.Full(Leaf{n:1}))
    let node=Node.Many(move children)
    let selected=first(&node)
    match *selected{Node.Empty=>{},Node.Many(nodes)=>{},Node.Full(leaf)=>{}};
    0
}
fn main()->I64{0}
"#,
        )
        .unwrap();
        let id = program
            .signatures
            .iter()
            .position(|s| s.name == "probe")
            .unwrap();
        let Stmt::Expr(expr) = &program.functions[id].body.statements[4] else {
            panic!("match")
        };
        let crate::ir::ExprKind::Match { value, .. } = &expr.kind else {
            panic!("match")
        };
        assert_eq!(
            tags(value),
            BTreeSet::from([0, 1, 2]),
            "type equality is not root address identity"
        );
    }

    #[test]
    fn untouched_lazy_incoming_storage_contributes_unknown_tags() {
        let program = crate::check_source(&format!(
            r#"
{TYPES}
fn probe(move target:&mut &mut Choice,flag:Bool)->Unit{{
    if flag{{**target=Choice.Empty}}
    match **target{{Choice.Empty=>{{}},Choice.Full(leaf)=>{{}}}}
}}
fn main()->I64{{0}}
"#
        ))
        .unwrap();
        let id = program
            .signatures
            .iter()
            .position(|s| s.name == "probe")
            .unwrap();
        let expr = program.functions[id].body.tail.as_ref().unwrap();
        let crate::ir::ExprKind::Match { value, .. } = &expr.kind else {
            panic!("match")
        };
        assert_eq!(tags(value), BTreeSet::from([0, 1]));
    }

    #[test]
    fn nested_shape_joins_do_not_turn_absence_into_payload_evidence() {
        let program = crate::check_source(&format!(
            r#"
{TYPES}
fn choose(flag:Bool)->Result[Choice,IoError]{{
    if flag{{Ok(Choice.Empty)}}else{{Err(IoError.Read)}}
}}
fn opaque()->Choice{{Choice.Empty}}
fn forward()->Choice{{opaque()}}
fn main()->I64{{0}}
"#
        ))
        .unwrap();
        let choose = program
            .signatures
            .iter()
            .position(|s| s.name == "choose")
            .unwrap();
        let value = program.functions[choose].body.tail.as_ref().unwrap();
        assert_eq!(tags(value), BTreeSet::from([0, 1]));
        assert_eq!(
            value.borrowing.presence.tags(&[Component::Variant(0)]),
            Some(&BTreeSet::from([0]))
        );
        assert!(
            value.borrowing.loans().next().is_none(),
            "shape is not DATA"
        );
        let forward = program
            .signatures
            .iter()
            .position(|s| s.name == "forward")
            .unwrap();
        assert_eq!(
            tags(program.functions[forward].body.tail.as_ref().unwrap()),
            BTreeSet::from([0, 1])
        );
    }
}
