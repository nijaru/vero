use super::{
    Case, FactId,
    diagram::{Atom, Diagram, Id, Variable},
    layout::Layout,
    view::View,
};
use std::collections::BTreeMap;

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum AtomValue {
    Tuple(Vec<FactId>),
    SourcePort(usize),
}

#[derive(Default)]
pub(super) struct Arena {
    pub diagram: Diagram,
    cases: Vec<Case>,
    interned_cases: BTreeMap<Case, FactId>,
    atoms: Vec<AtomValue>,
    interned_atoms: BTreeMap<AtomValue, Atom>,
    pub(super) columns: usize,
    front: Variable,
}

impl Arena {
    pub fn descriptor(&self, fact: FactId) -> &Case {
        let FactId::Descriptor(id) = fact else {
            panic!("a capability observation must be a descriptor");
        };
        &self.cases[id]
    }

    pub fn case(&mut self, mut case: Case) -> FactId {
        // DATA footprints disappear with the occurrence, not its frozen loans
        // or validity. Every image passes this boundary, including qualification.
        if case.value.supply.is_absent() {
            case.value.places.clear();
            case.value.address = super::Address::Exact;
        }
        if case.retired || case.value.supply.is_absent() {
            case.roles = None;
        }
        if let Some(&id) = self.interned_cases.get(&case) {
            return id;
        }
        let id = FactId::Descriptor(self.cases.len());
        self.cases.push(case.clone());
        self.interned_cases.insert(case, id);
        id
    }

    fn atom(&mut self, value: AtomValue) -> Atom {
        if let Some(&id) = self.interned_atoms.get(&value) {
            return id;
        }
        let id = self.atoms.len();
        self.atoms.push(value.clone());
        self.interned_atoms.insert(value, id);
        id
    }

    pub fn tuple(&mut self, tuple: Vec<FactId>) -> Atom {
        self.atom(AtomValue::Tuple(tuple))
    }

    pub fn source_port(&mut self, port: usize) -> Atom {
        self.atom(AtomValue::SourcePort(port))
    }

    pub fn tuple_field(&self, tuple: Atom, field: usize) -> FactId {
        let AtomValue::Tuple(fields) = &self.atoms[tuple] else {
            panic!("a tuple observation uses tuple atoms");
        };
        fields[field]
    }

    pub fn column(&mut self) -> Variable {
        let column = Variable::try_from(self.columns).expect("finite choice arena");
        self.columns += 1;
        column
    }

    // A selector precedes the functions it selects. Appending it after their
    // support would expand every internal assignment before choosing a row.
    pub fn front_column(&mut self) -> Variable {
        self.front = self.front.checked_sub(1).expect("finite choice arena");
        self.columns += 1;
        self.front
    }

    pub fn import(
        &mut self,
        source: &Self,
        layouts: &[std::rc::Rc<Layout>],
    ) -> Vec<std::rc::Rc<Layout>> {
        struct Import<'a> {
            source: &'a Arena,
            cases: BTreeMap<FactId, FactId>,
            tuples: BTreeMap<Atom, Atom>,
            columns: BTreeMap<Variable, Variable>,
            roots: BTreeMap<Id, Id>,
        }
        impl Import<'_> {
            fn case(&mut self, arena: &mut Arena, old: FactId) -> FactId {
                if !matches!(old, FactId::Descriptor(_)) {
                    return old;
                }
                if let Some(&id) = self.cases.get(&old) {
                    return id;
                }
                let id = arena.case(self.source.descriptor(old).clone());
                self.cases.insert(old, id);
                id
            }
            fn atom(&mut self, arena: &mut Arena, old: Atom) -> Atom {
                if let Some(&id) = self.tuples.get(&old) {
                    return id;
                }
                let id = match &self.source.atoms[old] {
                    AtomValue::Tuple(tuple) => {
                        let tuple = tuple.iter().map(|&case| self.case(arena, case)).collect();
                        arena.tuple(tuple)
                    }
                    AtomValue::SourcePort(port) => arena.source_port(*port),
                };
                self.tuples.insert(old, id);
                id
            }
            fn root(&mut self, arena: &mut Arena, old: Id) -> Id {
                if old < 2 {
                    return old;
                }
                if let Some(&id) = self.roots.get(&old) {
                    return id;
                }
                let node = self.source.diagram.get(old);
                let column = self.columns[&node.position];
                let edges = node
                    .edges
                    .iter()
                    .map(|(&atom, &next)| (self.atom(arena, atom), self.root(arena, next)))
                    .collect();
                let id = arena.diagram.node(column, edges);
                self.roots.insert(old, id);
                id
            }
            fn view(&mut self, arena: &mut Arena, view: &View) -> View {
                match view {
                    View::Constant(case) => View::Constant(self.case(arena, *case)),
                    View::Choice { column, cases } => {
                        let mapped = cases
                            .iter()
                            .map(|(&atom, view)| (self.atom(arena, atom), self.view(arena, view)))
                            .collect();
                        View::branch(self.columns[column], mapped)
                    }
                }
            }
        }
        let mut import = Import {
            source,
            cases: BTreeMap::new(),
            tuples: BTreeMap::new(),
            columns: BTreeMap::new(),
            roots: BTreeMap::new(),
        };
        // Preserve the source's variable order, not traversal order through roles.
        let columns = layouts
            .iter()
            .flat_map(|layout| layout.bindings.values().flat_map(View::support))
            .collect::<std::collections::BTreeSet<_>>();
        for column in columns {
            import.columns.insert(column, self.column());
        }
        layouts
            .iter()
            .map(|layout| {
                let root = import.root(self, layout.root);
                let bindings = layout
                    .bindings
                    .iter()
                    .map(|(position, view)| (position.clone(), import.view(self, view)))
                    .collect();
                std::rc::Rc::new(Layout { root, bindings })
            })
            .collect()
    }
}
