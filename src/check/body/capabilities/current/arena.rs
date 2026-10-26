use super::{
    Case, CaseId,
    diagram::{Atom, Diagram, Id, Variable},
    layout::{Layout, View},
};
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Arena {
    pub diagram: Diagram,
    pub cases: Vec<Case>,
    interned_cases: BTreeMap<Case, CaseId>,
    tuples: Vec<Vec<CaseId>>,
    interned_tuples: BTreeMap<Vec<CaseId>, Atom>,
    pub(super) columns: usize,
}

impl Arena {
    pub fn case(&mut self, case: Case) -> CaseId {
        if let Some(&id) = self.interned_cases.get(&case) {
            return id;
        }
        let id = self.cases.len();
        self.cases.push(case.clone());
        self.interned_cases.insert(case, id);
        id
    }

    pub fn tuple(&mut self, tuple: Vec<CaseId>) -> Atom {
        if let Some(&id) = self.interned_tuples.get(&tuple) {
            return id;
        }
        let id = self.tuples.len();
        self.tuples.push(tuple.clone());
        self.interned_tuples.insert(tuple, id);
        id
    }

    pub fn tuple_field(&self, tuple: Atom, field: usize) -> CaseId {
        self.tuples[tuple][field]
    }

    pub fn column(&mut self) -> Variable {
        let column = self.columns;
        self.columns += 1;
        column
    }

    pub fn import(
        &mut self,
        source: &Self,
        layouts: &[std::rc::Rc<Layout>],
    ) -> Vec<std::rc::Rc<Layout>> {
        struct Import<'a> {
            source: &'a Arena,
            cases: BTreeMap<CaseId, CaseId>,
            tuples: BTreeMap<Atom, Atom>,
            columns: BTreeMap<Variable, Variable>,
            roots: BTreeMap<Id, Id>,
        }
        impl Import<'_> {
            fn case(&mut self, arena: &mut Arena, old: CaseId) -> CaseId {
                if let Some(&id) = self.cases.get(&old) {
                    return id;
                }
                let id = arena.case(self.source.cases[old].clone());
                self.cases.insert(old, id);
                id
            }
            fn atom(&mut self, arena: &mut Arena, old: Atom) -> Atom {
                if let Some(&id) = self.tuples.get(&old) {
                    return id;
                }
                let tuple = self.source.tuples[old]
                    .iter()
                    .map(|&case| self.case(arena, case))
                    .collect();
                let id = arena.tuple(tuple);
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
                    View::Column { column, cases } => {
                        let mapped = cases
                            .iter()
                            .map(|(&atom, &case)| (self.atom(arena, atom), self.case(arena, case)))
                            .collect();
                        View::mapped(self.columns[column], mapped)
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
            .flat_map(|layout| layout.bindings.values().filter_map(View::column))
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
