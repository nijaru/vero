//! Current owned shape and bounded all-member collection envelopes.
//!
//! Shape supplies neither DATA, provenance nor authority. An Element still
//! summarizes coexistent instances, not one tag choice or one writable slot.
use super::{CheckedProgram, Ty, borrowing::Component};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq)]
enum Shape {
    Tags(BTreeSet<usize>),
    Collection(Members),
}

// A summary bounds the shape of EVERY possible member, not one selected member
// or an alternative owner. It proves no population, identity, DATA or Q. Nested
// nonempty member summaries widen to Unknown, keeping recursive owned graphs and
// loop state finite while retaining nested emptiness.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Members {
    Empty,
    Summary(Box<Presence>),
    Unknown,
}

impl Members {
    fn merge(&mut self, other: &Self) {
        match (&mut *self, other) {
            (_, Self::Empty) | (Self::Unknown, _) => {}
            (Self::Empty, _) | (_, Self::Unknown) => *self = other.clone(),
            (Self::Summary(left), Self::Summary(right)) => left.merge(right),
        }
    }
}

impl Shape {
    fn merge(&mut self, other: &Self) {
        match (self, other) {
            (Self::Tags(left), Self::Tags(right)) => left.extend(right),
            (Self::Collection(left), Self::Collection(right)) => left.merge(right),
            _ => panic!("shape nodes at one typed path must agree"),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Presence {
    nodes: BTreeMap<Vec<Component>, Shape>,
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

    // An envelope excludes a role only when EVERY possible member excludes it.
    // This never makes incompatible tags from different members contradictory.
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
                Component::Element => {
                    return match self.nodes.get(&path[..index]) {
                        Some(Shape::Collection(Members::Empty)) => false,
                        Some(Shape::Collection(Members::Summary(members))) => {
                            members.may_contain(&path[index + 1..])
                        }
                        _ => true,
                    };
                }
                Component::Field(_) => {}
            }
        }
        true
    }

    pub fn empty_collection(&mut self) {
        self.nodes.insert(vec![], Shape::Collection(Members::Empty));
    }

    pub fn select(&mut self, path: &[Component], tag: usize) {
        self.select_from(path, BTreeSet::from([tag]));
    }

    pub fn select_from(&mut self, path: &[Component], tags: BTreeSet<usize>) {
        assert!(!tags.is_empty(), "a continuing sum has a possible tag");
        assert!(
            !path.contains(&Component::Element),
            "one tag choice cannot select all members"
        );
        self.nodes.retain(|nested, _| {
            !nested.starts_with(path)
                || nested.len() == path.len()
                || matches!(nested.get(path.len()), Some(Component::Variant(tag)) if tags.contains(tag))
        });
        self.nodes.insert(path.to_vec(), Shape::Tags(tags));
    }

    pub fn tags(&self, path: &[Component]) -> Option<&BTreeSet<usize>> {
        if let Some(index) = path.iter().position(|part| *part == Component::Element) {
            return match self.nodes.get(&path[..index]) {
                Some(Shape::Collection(Members::Summary(members))) => {
                    members.tags(&path[index + 1..])
                }
                _ => None,
            };
        }
        match self.nodes.get(path) {
            Some(Shape::Tags(tags)) => Some(tags),
            _ => None,
        }
    }

    // Accessible nodes get explicit unknown shape before alternative flow
    // merges. A missing nested node then means inactive storage, not unknown
    // contents. Classification prunes borrow-free, hook-free nominal graphs.
    pub fn complete(&mut self, program: &CheckedProgram, ty: &Ty) {
        let mut pending = vec![(vec![], ty.clone())];
        while let Some((path, ty)) = pending.pop() {
            // A family is one opaque graph occurrence. Its internal tags and
            // populations come from whole-graph substitution, not a schema walk.
            if matches!(ty, Ty::Parameter(_)) {
                continue;
            }
            if !program.contains_borrow(&ty) && !program.has_drop_hook(&ty) {
                continue;
            }
            let children = match &ty {
                Ty::Record(..) | Ty::Tuple(_) => (0..program.product_len(&ty).expect("product"))
                    .map(|field| (Component::Field(field), program.field_type(&ty, field)))
                    .collect::<Vec<_>>(),
                Ty::Enum(id, _) => {
                    let Shape::Tags(tags) = self.nodes.entry(path.clone()).or_insert_with(|| {
                        Shape::Tags((0..program.enums[*id].variants.len()).collect())
                    }) else {
                        panic!("typed enum shape")
                    };
                    tags.iter()
                        .filter_map(|&tag| {
                            program
                                .variant_type(&ty, tag)
                                .map(|payload| (Component::Variant(tag), payload))
                        })
                        .collect()
                }
                Ty::Result(ok, error) => {
                    let Shape::Tags(tags) = self
                        .nodes
                        .entry(path.clone())
                        .or_insert_with(|| Shape::Tags(BTreeSet::from([0, 1])))
                    else {
                        panic!("typed Result shape")
                    };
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
                Ty::List(_) | Ty::Slice(_) => {
                    self.nodes
                        .entry(path.clone())
                        .or_insert(Shape::Collection(Members::Unknown));
                    vec![]
                }
                // References address separate current storage; collection
                // indirection is not unfolded into an infinite recursive schema.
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
        self.embed_at(&[], other);
    }

    pub fn embed(&mut self, component: Component, other: &Self) {
        self.embed_at(&[component], other);
    }

    pub fn embed_at(&mut self, prefix: &[Component], other: &Self) {
        if let Some(index) = prefix.iter().position(|part| *part == Component::Element) {
            if let Some(Shape::Collection(Members::Summary(members))) =
                self.nodes.get_mut(&prefix[..index])
            {
                members.embed_at(&prefix[index + 1..], other);
                members.widen_nested_members();
            }
            return;
        }
        for (path, shape) in &other.nodes {
            let mut nested = prefix.to_vec();
            nested.extend_from_slice(path);
            self.nodes
                .entry(nested)
                .and_modify(|current| current.merge(shape))
                .or_insert_with(|| shape.clone());
        }
    }

    pub fn subtree(&self, prefix: &[Component]) -> Self {
        if let Some(index) = prefix.iter().position(|part| *part == Component::Element) {
            return match self.nodes.get(&prefix[..index]) {
                Some(Shape::Collection(Members::Summary(members))) => {
                    members.subtree(&prefix[index + 1..])
                }
                _ => Self::default(),
            };
        }
        Self {
            nodes: self
                .nodes
                .iter()
                .filter(|(path, _)| path.starts_with(prefix))
                .map(|(path, shape)| (path[prefix.len()..].to_vec(), shape.clone()))
                .collect(),
        }
    }

    pub fn replace(&mut self, prefix: &[Component], value: &Self) {
        if prefix.contains(&Component::Element) {
            // One selected write cannot replace the unselected members' shape.
            self.embed_at(prefix, value);
            return;
        }
        self.nodes.retain(|path, _| !path.starts_with(prefix));
        self.embed_at(prefix, value);
    }

    pub fn insert_member(&mut self, collection: &[Component], value: &Self) {
        if let Some(index) = collection
            .iter()
            .position(|part| *part == Component::Element)
        {
            if let Some(Shape::Collection(Members::Summary(members))) =
                self.nodes.get_mut(&collection[..index])
            {
                members.insert_member(&collection[index + 1..], value);
                members.widen_nested_members();
            }
            return;
        }
        let mut member = value.clone();
        member.widen_nested_members();
        match self
            .nodes
            .entry(collection.to_vec())
            .or_insert(Shape::Collection(Members::Unknown))
        {
            shape @ Shape::Collection(Members::Empty) => {
                *shape = Shape::Collection(Members::Summary(Box::new(member)));
            }
            Shape::Collection(Members::Summary(members)) => members.merge(&member),
            Shape::Collection(Members::Unknown) => {}
            _ => panic!("typed collection shape"),
        }
    }

    fn widen_nested_members(&mut self) {
        for shape in self.nodes.values_mut() {
            if let Shape::Collection(members @ Members::Summary(_)) = shape {
                *members = Members::Unknown;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::{Expr, Stmt};

    const TYPES: &str = "struct Leaf{n:i64}\nimpl Drop for Leaf{fn drop(self:mut Leaf)->void{}}\nenum Choice{Empty,Full(Leaf)}";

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
    fn empty_collections_survive_value_flow_but_not_population_or_opaque_effects() {
        let program = crate::check_source(
            r#"
fn grow[origin a](target:mut List[ref[a] i64],value:ref[a] i64)->void{target.try_push(value).unwrap()}
fn empty[origin a](value:ref[a] i64)->List[ref[a] i64]{List[_].new()}
struct Saved[origin a]{items:List[ref[a] i64]}
fn probe[origin a](value:ref[a] i64,flag:bool)->void{
    let fresh:List[ref[a] i64]=List[_].new()
    let moved=move fresh
    var changed:List[ref[a] i64]=List[_].new()
    changed.try_push(value).unwrap()
    let pushed=move changed
    var nested:List[List[ref[a] i64]]=List[_].new()
    nested.try_push(List[_].new()).unwrap()
    let nested_pushed=move nested
    var target:List[ref[a] i64]=List[_].new()
    grow(mut target,value)
    let mutated=move target
    let returned=empty(value)
    let both:List[ref[a] i64]=if flag{List[_].new()}else{List[_].new()}
    let mixed:List[ref[a] i64]=if flag{List[_].new()}else{empty(value)}
    let record:Saved[origin a]=Saved{items:List[_].new()}
    let Saved{items:field}=move record
    let field_moved=move field
    var looped:List[ref[a] i64]=List[_].new()
    while flag{looped.try_push(value).unwrap()}
    let after_loop=move looped
    let choice:Result[List[ref[a] i64],void]=if flag{Ok(List[_].new())}else{Err(())}
}
fn main()->i64{0}
"#,
        )
        .unwrap();
        let id = program
            .signatures
            .iter()
            .position(|s| s.name == "probe")
            .unwrap();
        let function = &program.functions[id];
        let values = function
            .body
            .statements
            .iter()
            .filter_map(|stmt| {
                if let Stmt::Let { local, value } = stmt {
                    Some((function.locals[*local].name.as_str(), value))
                } else {
                    None
                }
            })
            .collect::<BTreeMap<_, _>>();
        for name in ["fresh", "moved", "both", "field_moved"] {
            assert!(
                !values[name]
                    .borrowing
                    .presence
                    .may_contain(&[Component::Element]),
                "{name}"
            );
            assert!(
                !values[name]
                    .borrowing
                    .presence
                    .contains_always(&[Component::Element])
            );
            assert!(
                values[name].borrowing.loans().next().is_none(),
                "emptiness is not DATA"
            );
        }
        for name in [
            "pushed",
            "nested_pushed",
            "mutated",
            "returned",
            "mixed",
            "after_loop",
        ] {
            assert!(
                values[name]
                    .borrowing
                    .presence
                    .may_contain(&[Component::Element]),
                "{name}"
            );
        }
        assert!(
            !values["record"]
                .borrowing
                .presence
                .may_contain(&[Component::Field(0), Component::Element])
        );
        let choice = values["choice"];
        assert!(
            !choice
                .borrowing
                .presence
                .may_contain(&[Component::Variant(0), Component::Element])
        );
        assert!(
            function
                .loans
                .targets(choice.borrowing.loans())
                .iter()
                .all(|target| { matches!(target, crate::ir::loans::Target::Lifetime(_)) }),
            "vacuity is not physical DATA"
        );
    }

    #[test]
    fn member_envelopes_cover_coexistence_joins_loops_and_bounded_nesting() {
        use Component::{Element, Variant};
        let program = crate::check_source(
            r#"
enum Choice[origin a]{Empty,A(ref[a] i64),B(ref[a] i64)}
fn change[origin a](values:mut List[Choice[origin a]],anchor:ref[a] i64)->void{values.try_push(Choice.A(anchor)).unwrap()}
fn probe[origin a](anchor:ref[a] i64,flag:bool)->void{
    var one:List[Choice[origin a]]=List[_].new()
    one.try_push(Choice.Empty).unwrap()
    while flag{one.try_push(Choice.B(anchor)).unwrap()}
    let repeated=move one
    var two:List[Choice[origin a]]=List[_].new()
    two.try_push(Choice.A(anchor)).unwrap();two.try_push(Choice.B(anchor)).unwrap()
    let mixed=move two
    let joined=if flag{move repeated}else{move mixed}
    var nested:List[List[Choice[origin a]]]=List[_].new()
    nested.try_push(List[_].new()).unwrap()
    let empty_members=move nested
    var unknown:List[Choice[origin a]]=List[_].new()
    unknown.try_push(Choice.B(anchor)).unwrap()
    change(mut unknown,anchor)
    let opaque=move unknown
}
struct Leaf{n:i64}
impl Drop for Leaf{fn drop(self:mut Leaf)->void{}}
enum Node{Empty,Many(List[Node]),Full(Leaf)}
fn recursive(flag:bool)->void{
    var forest:List[Node]=List[_].new()
    while flag{let previous=move forest;forest=List[_].new();forest.try_push(Node.Many(move previous)).unwrap()}
    let bounded=move forest
}
fn main()->i64{0}
"#,
        )
        .unwrap();
        let id = program
            .signatures
            .iter()
            .position(|s| s.name == "probe")
            .unwrap();
        let function = &program.functions[id];
        let values = function
            .body
            .statements
            .iter()
            .filter_map(|stmt| {
                if let Stmt::Let { local, value } = stmt {
                    Some((
                        function.locals[*local].name.as_str(),
                        &value.borrowing.presence,
                    ))
                } else {
                    None
                }
            })
            .collect::<BTreeMap<_, _>>();
        assert!(!values["repeated"].may_contain(&[Element, Variant(1)]));
        assert!(values["repeated"].may_contain(&[Element, Variant(2)]));
        for name in ["mixed", "joined", "opaque"] {
            for tag in [1, 2] {
                assert!(values[name].may_contain(&[Element, Variant(tag)]), "{name}");
            }
        }
        assert!(!values["empty_members"].may_contain(&[Element, Element]));
        assert!(!values["repeated"].contains_always(&[Element, Variant(2)]));
        assert!(!incompatible(
            &[Element, Variant(1)],
            &[Element, Variant(2)]
        ));
        let id = program
            .signatures
            .iter()
            .position(|s| s.name == "recursive")
            .unwrap();
        let Stmt::Let { value, .. } = program.functions[id].body.statements.last().unwrap() else {
            panic!("bounded binding")
        };
        assert!(
            value
                .borrowing
                .presence
                .may_contain(&[Element, Variant(1), Element, Variant(2)]),
            "recursive member details widen rather than grow each loop iteration"
        );
    }

    #[test]
    fn member_replacement_preserves_unselected_shapes_and_unknown_population() {
        use Component::{Element, Variant};
        let mut a = Presence::default();
        a.select(&[], 1);
        let mut b = Presence::default();
        b.select(&[], 2);
        let mut members = Presence::default();
        members.empty_collection();
        members.insert_member(&[], &a);
        members.replace(&[Element], &b);
        assert!(members.may_contain(&[Element, Variant(1)]));
        assert!(members.may_contain(&[Element, Variant(2)]));
        let mut unknown = Presence::default();
        unknown.insert_member(&[], &a);
        members.merge(&unknown);
        assert!(
            members.may_contain(&[Element, Variant(0)]),
            "one insertion into an unknown population cannot exclude old members"
        );
    }

    #[test]
    fn untouched_incoming_collections_and_weak_choices_remain_unknown() {
        let program = crate::check_source(
            r#"
fn lazy[origin a,origin slot](target:mut[slot] List[ref[a] i64],flag:bool)->int
where origin a:slot{
    if flag{deref target=List[_].new()}
    target.len()
}
fn pick[origin a,origin slot](flag:bool,left:mut[slot] List[ref[a] i64],
    right:mut[slot] List[ref[a] i64])->mut[slot] List[ref[a] i64]
where origin a:slot{if flag{left}else{right}}
fn probe[origin a](value:ref[a] i64,flag:bool)->void{
    var left:List[ref[a] i64]=List[_].new()
    var right:List[ref[a] i64]=List[_].new()
    right.try_push(value).unwrap()
    let selected=pick(flag,mut left,mut right)
    let length=selected.len()
}
fn main()->i64{0}
"#,
        )
        .unwrap();
        for name in ["lazy", "probe"] {
            let id = program
                .signatures
                .iter()
                .position(|s| s.name == name)
                .unwrap();
            let function = &program.functions[id];
            let expression = if name == "lazy" {
                function.body.tail.as_ref().unwrap().as_ref()
            } else {
                let Stmt::Let { value, .. } = function.body.statements.last().unwrap() else {
                    panic!("length binding");
                };
                value
            };
            let crate::ir::ExprKind::Call { args, .. } = &expression.kind else {
                panic!("collection length call");
            };
            assert!(
                args[0]
                    .value
                    .borrowing
                    .presence
                    .may_contain(&[Component::Element]),
                "{name}"
            );
        }
    }

    #[test]
    fn initialized_tags_survive_moves_exchange_and_opaque_mutation() {
        let program = crate::check_source(&format!(
            r#"
{TYPES}
fn mutate(choice:mut Choice)->void{{deref choice=Choice.Full(Leaf{{n:1}})}}
fn write(target:mut Choice)->void{{deref target=Choice.Full(Leaf{{n:2}})}}
fn probe()->i64{{
    var choice=Choice.Empty
    let old=replace(mut choice,Choice.Full(Leaf{{n:0}}))
    let selected=move choice
    var changed=Choice.Empty
    mutate(mut changed)
    let unknown=move changed
    var referenced=Choice.Empty
    write(mut referenced)
    let unknown_ref=move referenced
    0
}}
fn main()->i64{{0}}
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
struct Leaf{n:i64}
impl Drop for Leaf{fn drop(self:mut Leaf)->void{}}
enum Inner{Empty,Full(Leaf)}
enum Outer{A(Inner),B(Inner),C(Inner)}
fn get(value:ref Outer)->ref Inner{match value{Outer.A(inner)=>{inner},Outer.B(inner)=>{inner},Outer.C(inner)=>{inner}}}
fn get_mut(value:mut Outer)->mut Inner{match mut deref value{Outer.A(inner)=>{inner},Outer.B(inner)=>{inner},Outer.C(inner)=>{inner}}}
fn probe()->i64{
    var outer=Outer.C(Inner.Empty)
    let selected=get(ref outer)
    match selected{Inner.Empty=>{},Inner.Full(leaf)=>{}};
    deref get_mut(mut outer)=Inner.Empty
    let moved=move outer
    0
}
fn main()->i64{0}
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
fn make()->Bytes{var b=Bytes.new();b.push(65).unwrap();b}
struct Inner{head:i64,payload:Bytes}
struct Outer{inner:Inner,padding:i64}
fn get(value:ref Outer)->ref Inner{ref value.inner}
fn main()->i64{
    var outer=Outer{inner:Inner{head:0,payload:make()},padding:0}
    let selected=get(ref outer)
    let child=selected.payload.view()
    outer.inner=Inner{head:1,payload:make()}
    i64.from(child.at(0))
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
struct Leaf{n:i64}
impl Drop for Leaf{fn drop(self:mut Leaf)->void{}}
enum Node{Empty,Many(List[Node]),Full(Leaf)}
fn first(value:ref Node)->ref Node{
    match value{Node.Empty=>{value},Node.Many(nodes)=>{ref nodes[0]},Node.Full(leaf)=>{value}}
}
fn probe()->i64{
    var children:List[Node]=List[_].new()
    children.try_push(Node.Full(Leaf{n:1})).unwrap()
    let node=Node.Many(move children)
    let selected=first(ref node)
    match selected{Node.Empty=>{},Node.Many(nodes)=>{},Node.Full(leaf)=>{}};
    0
}
fn main()->i64{0}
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
fn probe(target:mut mut Choice,flag:bool)->void{{
    if flag{{deref deref target=Choice.Empty}}
    match mut deref deref target{{Choice.Empty=>{{}},Choice.Full(leaf)=>{{}}}}
}}
fn main()->i64{{0}}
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
fn choose(flag:bool)->Result[Choice,IoError]{{
    if flag{{Ok(Choice.Empty)}}else{{Err(IoError.Read)}}
}}
fn opaque()->Choice{{Choice.Empty}}
fn forward()->Choice{{opaque()}}
fn main()->i64{{0}}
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
